import java.io.IOException;
import java.nio.file.*;
import java.util.*;

import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.properties.AttachFace;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.levelgen.structure.templatesystem.StructurePlaceSettings;

// Sample in the server tick hook immediately after a real lever pull. Zero
// means visible in that hook, before the next scheduled tick or block event.
final class InstantProbe {
    static final int HOLD = 20, MAX = 12, REST = 24;
    final List<String> names;
    final List<Link> links = new ArrayList<>();
    final int cycles, words;
    int time = -100, step, batch;
    final List<Run> runs = new ArrayList<>();
    final StringBuilder csv = new StringBuilder("build,rotation,site,x,y,z,on,off,errors,AB_peak,BA_peak,AB_extra,BA_extra,reset_bad_cycles,clock_bad_cycles\n");

    record Run(int high, int low) {
        int period() { return high + low; }
    }

    InstantProbe(boolean stress) {
        cycles = stress ? 64 : 8;
        words = stress ? 512 : 64;
        try { names = Files.readAllLines(Path.of("instant.txt")); }
        catch (IOException e) { throw new RuntimeException(e); }
        if (names.size()!=17 || new HashSet<>(names).size()!=17) throw new AssertionError("Missing links");
        runs.add(new Run(HOLD,HOLD));
        for (int low=MAX;low>0;low--) runs.add(new Run(HOLD,low));
        for (int half=MAX;half>0;half--) runs.add(new Run(half,half));
    }

    static class Link extends Probe.Build {
        final Rotation turn;
        final int site;
        final BlockPos origin;
        final boolean hybrid, borrow, raw, pulse, piston;
        final int digits;
        final List<BlockPos> rails = new ArrayList<>();
        BlockPos lever, tap;
        int on=-1, off=-1, errors, last, changed, delay, expected;
        final int[] peak = new int[2], extra = new int[2];
        final int[] reset = new int[MAX+1], clock = new int[MAX+1];
        final BitSet bad = new BitSet();

        Link(ServerLevel w, String name, int index, Rotation turn, int site) {
            super(name);
            this.turn=turn;
            this.site=site;
            raw=name.endsWith("_raw4");
            borrow=name.startsWith("borrow");
            digits=borrow || name.startsWith("carry") ? Character.digit(name.charAt(name.length()-1),10) : 0;
            hybrid=name.equals("hybrid") || name.equals("gated");
            pulse=name.equals("rail") || name.equals("observer");
            piston=name.startsWith("piston");
            var template=w.getServer().getStructureTemplateManager().get(Identifier.parse("hexwire:"+name)).orElseThrow();
            var size=template.getSize();
            var far=new BlockPos(size.getX()-1,0,size.getZ()-1).rotate(turn);
            // Two offsets within one chunk and one straddling a loaded seam.
            int x=64+32*turn.ordinal(), z=64+32*(site+3*(index/9));
            int dx=site==2 && Math.abs(far.getX())>=2 ? 15-Math.abs(far.getX())/2 : site+1;
            int dz=site==2 && Math.abs(far.getZ())>=2 ? 15-Math.abs(far.getZ())/2 : site+1;
            origin=new BlockPos(x+dx-Math.min(0,far.getX()),64+24*(index%9),z+dz-Math.min(0,far.getZ()));
            if (!template.placeInWorld(w,origin,origin,new StructurePlaceSettings().setRotation(turn),w.getRandom(),3))
                throw new AssertionError("Placement failed "+name);
            for (int y=1;y<size.getY();y++) for (int k=0;k<size.getZ();k++) for (int i=0;i<size.getX();i++) {
                BlockPos p=pos(i,y,k);
                var state=w.getBlockState(p);
                var floor=w.getBlockState(p.below());
                if (state.is(Blocks.POWERED_RAIL)) rails.add(p);
                if (state.is(Blocks.REDSTONE_WIRE) && floor.is(Blocks.GOLD_BLOCK)) pads.add(p);
                if (!state.is(Blocks.SMOOTH_STONE)) continue;
                if (floor.is(Blocks.CONCRETE.blue()) && (digits>0 || hybrid))
                    attachReader(w,p,turn.rotate(Direction.WEST),a);
                else if (floor.is(Blocks.CONCRETE.orange()))
                    attachReader(w,p,turn.rotate(hybrid ? Direction.SOUTH : Direction.WEST),b);
                else if (floor.is(Blocks.CONCRETE.lime()) || floor.is(Blocks.CONCRETE.blue())) {
                    Direction face=turn.rotate(hybrid ? Direction.NORTH : Direction.WEST);
                    if (lever!=null) throw new AssertionError("Extra binary port");
                    lever=p.relative(face);
                    w.setBlockAndUpdate(lever,Blocks.LEVER.defaultBlockState()
                        .setValue(LeverBlock.FACE,AttachFace.WALL).setValue(LeverBlock.FACING,face));
                    if (digits>0) tap=p.relative(turn.rotate(Direction.EAST)).above(4*digits-2);
                }
            }
            if (lever==null || a.size()!=(hybrid?1:digits) || a.size()!=b.size()
                    || rails.size()!=(name.equals("rail")?9:0) || pads.size()!=(name.matches("bus|buffer|boost")?3:1))
                throw new AssertionError("Incorrect ports on "+name);
        }

        BlockPos pos(int x,int y,int z) { return origin.offset(new BlockPos(x,y,z).rotate(turn)); }

        void set(ServerLevel w, boolean high) {
            var state=w.getBlockState(lever);
            if (state.getValue(LeverBlock.POWERED)!=high)
                ((LeverBlock)Blocks.LEVER).pull(state,w,lever,null);
        }

        void error(String msg) {
            if (++errors==1) System.out.printf("HEXWIRE %s %s site=%d %s%n",name,turn,site,msg);
        }

        // Replay identical word transitions in both input orders. The last
        // word sets up all-propagate digits or 13-4 for the binary sweep.
        void word(ServerLevel w, int row, int total, int tick) {
            if (digits==0 && !hybrid) return;
            // Restore the previous word between paired drives, alternating
            // which order goes first. Discard the restore from timing stats.
            int pair=row/3, order=(pair&1) ^ (row%3==2 ? 1:0);
            int i=row%3==1 ? pair-1:pair;
            if (tick==0) {
                last=read(w,0);
                changed=delay=0;
                var random=new Random(437L+i*65537L);
                int mask=(1<<(4*a.size()))-1;
                int x=random.nextInt(mask+1), y=random.nextInt(mask+1);
                boolean control=(i&1)==0;
                if (i%4==0 && !hybrid) y=borrow ? x : mask-x;
                if (i<0) {
                    x=y=0;
                    control=false;
                } else if (i==total-1) {
                    x=hybrid?13:0;
                    y=hybrid?4:borrow?0:mask;
                    control=false;
                }
                expected=hybrid ? (control?0:Math.max(0,x-y))
                    : (borrow ? x<y+(control?1:0) : x+y+(control?1:0)>mask) ? 15:0;
                if (raw) {
                    int g=control ? 17-4*digits : 0, k=0;
                    for (int d=0;d<digits;d++) {
                        int av=(x>>(4*d))&15, bv=(y>>(4*d))&15;
                        int diff=borrow ? bv-av : av+bv-15;
                        int strength=15-4*(digits-d-1);
                        if (diff>0) g=strength;
                        if (diff<0) k=strength-1;
                    }
                    if ((g>k)!=(expected>0)) throw new AssertionError("Invalid flag oracle");
                    expected=Math.max(0,g-k);
                }
                if (order==1) set(w,control);
                for (int j=0;j<a.size();j++) {
                    int d=order==0?j:a.size()-1-j;
                    if (order==1) drive(w,List.of(b.get(d)),(y>>(4*d))&15);
                    drive(w,List.of(a.get(d)),(x>>(4*d))&15);
                    if (order==0) drive(w,List.of(b.get(d)),(y>>(4*d))&15);
                }
                if (order==0) set(w,control);
            }
            int value=read(w,0);
            if (last!=value) changed++;
            last=value;
            if (value!=expected) delay=tick+1;
            if (tick==REST-1) {
                if (last!=expected) error("word "+row+" got "+last+" expected "+expected);
                if (row%3!=1) {
                    peak[order]=Math.max(peak[order],delay);
                    if (changed>1) extra[order]++;
                }
            }
        }

        int level(boolean high) {
            return switch (name) {
                case "bus" -> high?4:0;
                case "buffer" -> high?5:0;
                case "boost" -> high?14:0;
                case "hybrid","gated" -> high?0:9;
                default -> high?(raw?17-4*digits:15):0;
            };
        }

        void checkPassive(ServerLevel w, boolean high) {
            if (name.equals("bus")) for (int j=0;j<pads.size();j++) {
                if (read(w,j)!=level(high)) error("dust missed same-tick edge");
            }
            for (var rail:rails) if (w.getBlockState(rail).getValue(BlockStateProperties.POWERED)!=high)
                error("rail missed same-tick edge");
            if (tap!=null && w.getBlockState(tap).getValue(BlockStateProperties.POWER)!=(high?17-4*digits:0))
                error("ladder missed same-tick edge");
        }

        void sample(ServerLevel w, Run run, int t, int cycles, boolean reference) {
            int p=run.period(), duration=p*cycles;
            boolean high=t>=0 && t<duration && t%p<run.high;
            set(w,high);
            if (name.equals("prime") && t+1<duration && ((t+1)%p==0 || (t+1)%p==run.high)) {
                set(w,!high);
                set(w,high);
            }
            if (t<0) {
                // Both edges in the same server callback. Inspect after each
                // pull, before an end-of-tick sample could hide the pulse.
                if (t==-12 && (name.equals("bus") || tap!=null || !rails.isEmpty())) {
                    set(w,true);
                    checkPassive(w,true);
                    set(w,false);
                    checkPassive(w,false);
                }
                if (t==-1 && read(w,0)!=level(false)) error("did not reset");
                return;
            }
            int value=read(w,0);
            for (int j=1;j<pads.size();j++) if (read(w,j)!=value) error("unequal taps");
            checkPassive(w,high);
            // Learn latency from the first isolated edges. All following
            // samples, including the tail, must match the shifted waveform.
            if (reference) {
                if (t<HOLD && on<0 && value==level(true)) on=t;
                if (t>=HOLD && t<2*HOLD && off<0 && value==(pulse?15:level(false))) off=t-HOLD;
            }
            int want=level(false);
            if (pulse) {
                if ((on>=0 && inPulse(t-on,p,duration)) || (off>=0 && inPulse(t-run.high-off,p,duration))) want=15;
                if (Math.min(run.high,run.low)<=2) bad.set(Math.min(t/p,cycles-1));
            } else if (on>=0 && t>=on) {
                int start=(t-on)/p*p;
                if (start<duration && (off<0 || t-start<run.high+off)) want=level(true);
                if (off>=0 && (on>=run.high+off || run.high+off>=p+on)) bad.set(Math.min(t/p,cycles-1));
            }
            if (value!=want) bad.set(Math.min(t/p,cycles-1));
            if (t==duration+REST-1) {
                if (reference) {
                    if (on<0 || off<0 || !bad.isEmpty()) error("isolated waveform "+on+"/"+off+" bad="+bad);
                } else {
                    (run.high==HOLD?reset:clock)[run.low]=bad.cardinality();
                }
                bad.clear();
                // Brief drives can leave a sticky piston without its block.
                // Start each independent sweep with a fresh mechanical line.
                if (piston) {
                    int stages=name.equals("piston1")?1:3;
                    for (int j=1;j<=3*stages;j++) w.setBlockAndUpdate(pos(j,1,0),Blocks.AIR.defaultBlockState());
                    var template=w.getServer().getStructureTemplateManager().get(Identifier.parse("hexwire:"+name)).orElseThrow();
                    if (!template.placeInWorld(w,origin,origin,new StructurePlaceSettings().setRotation(turn),w.getRandom(),3))
                        throw new AssertionError("Cannot reset "+name);
                }
            }
        }

        boolean inPulse(int t,int period,int duration) {
            return t>=0 && t<duration && t%period<2;
        }
    }

    void tick(GameTestServer server) {
        var w=server.overworld();
        if (time==-100) for (int x=3;x<12;x++) for (int z=3;z<16;z++) w.setChunkForced(x,z,true);
        if (time==-50) for (int i=0;i<names.size();i++) for (var r:Rotation.values())
            for (int site=0;site<3;site++) links.add(new Link(w,names.get(i),i,r,site));
        if (time++<0) return;
        if (time<=3*words*REST) {
            int row=(time-1)/REST;
            for (int i=0;i<links.size();i++) links.get(row%2==0?i:links.size()-1-i).word(w,row,words,(time-1)%REST);
            return;
        }
        var run=runs.get(batch);
        int t=step-REST;
        boolean reverse=(Math.max(0,t)/run.period())%2==1;
        for (int i=0;i<links.size();i++) links.get(reverse?links.size()-1-i:i).sample(w,run,t,cycles,batch==0);
        if (++step==run.period()*cycles+2*REST) {
            step=0;
            if (++batch==runs.size()) finish(server);
        }
    }

    static String counts(int[] v) {
        var s=new StringJoiner(" ");
        for (int i=1;i<=MAX;i++) s.add(Integer.toString(v[i]));
        return s.toString();
    }

    void finish(GameTestServer server) {
        int errors=0;
        for (String name:names) {
            var group=links.stream().filter(l->l.name.equals(name)).toList();
            var rising=new IntSummaryStatistics();
            var falling=new IntSummaryStatistics();
            int[] reset=new int[MAX+1], clock=new int[MAX+1];
            int failures=0;
            for (var l:group) {
                rising.accept(l.on);
                falling.accept(l.off);
                failures+=l.errors;
                for (int i=1;i<=MAX;i++) { reset[i]+=l.reset[i]; clock[i]+=l.clock[i]; }
                var o=l.origin;
                csv.append(String.join(",",name,l.turn.toString(),""+l.site,""+o.getX(),""+o.getY(),""+o.getZ(),
                    ""+l.on,""+l.off,""+l.errors,""+l.peak[0],""+l.peak[1],""+l.extra[0],""+l.extra[1],
                    counts(l.reset),counts(l.clock))).append('\n');
            }
            int gap=1,half=1;
            while (gap<=MAX && reset[gap]!=0) gap++;
            while (half<=MAX && clock[half]!=0) half++;
            // Keep the 26.4.1 timing envelope as a regression check. Faster
            // settings are exploratory and failures there remain in the CSV.
            int[] limits=switch(name) {
                case "bus" -> new int[]{0,0,1,1};
                case "prime" -> new int[]{1,1,2,2};
                case "observer","rail" -> new int[]{2,2,4,4};
                case "piston1" -> new int[]{3,1,3,3};
                case "piston3" -> new int[]{9,1,3,9};
                case "carry1","carry4","borrow1","borrow4" -> new int[]{4,4,2,2};
                case "gated" -> new int[]{4,4,3,3};
                case "plain","buffer","boost","hybrid","carry_raw4","borrow_raw4" -> new int[]{2,2,2,2};
                default -> throw new AssertionError(name);
            };
            if (group.size()!=12 || rising.getMax()>limits[0] || falling.getMax()>limits[1]) failures++;
            for (int i=limits[2];i<=MAX;i++) if (reset[i]!=0) failures++;
            for (int i=limits[3];i<=MAX;i++) if (clock[i]!=0) failures++;
            System.out.printf("HEXWIRE %s failures=%d rise=%d..%d fall=%d..%d min_gap=%d min_period=%d reset_bad=[%s] clock_bad=[%s]%n",
                name,failures,rising.getMin(),rising.getMax(),falling.getMin(),falling.getMax(),gap,2*half,counts(reset),counts(clock));
            errors+=failures;
        }
        try {
            Files.writeString(Path.of("instant.csv"),csv);
            if (errors==0) Files.writeString(Path.of("verified.txt"),"Verified "+links.size()+" link placements, "
                +cycles+" cycles per setting, "+words+" arithmetic vectors per drive order.");
        } catch (IOException e) { throw new RuntimeException(e); }
        server.halt(false);
    }
}
