import java.io.IOException;
import java.nio.file.*;
import java.util.*;

import net.minecraft.core.BlockPos;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;

// Drive the actual NBT exports through the same two-tick barrel readers as the benchmarks.
final class PrimitiveProbe {
    static final int WINDOW = 24;
    final int trials;
    final List<String> names;
    final List<Probe.Build> parts = new ArrayList<>();
    int time = -100, errors;
    final Map<String,Integer> failures = new LinkedHashMap<>();

    PrimitiveProbe(boolean stress) {
        trials = stress ? 512 : 64;
        try { names = Files.readAllLines(Path.of("primitives.txt")); }
        catch (IOException e) { throw new RuntimeException(e); }
        if (names.size()!=50 || new HashSet<>(names).size()!=50) throw new AssertionError("Missing tests");
    }

    BlockPos origin(int i) {
        return new BlockPos(67 + 16*(i%4), 64, 67 + 8*(i/4));
    }

    void load(ServerLevel world, String name) {
        BlockPos at = origin(parts.size());
        var part = new Probe.Build(name);
        part.load(world,at);
        boolean constant = name.matches("(cake|lectern|furnace)_.*");
        boolean memory = name.equals("locked") || name.equals("feedback");
        if (part.a.size()!=(constant?0:1) || part.b.size()!=(memory?1:0))
            throw new AssertionError("Incorrect ports on "+name);
        if (constant) {
            Block block = name.startsWith("cake") ? Blocks.CAKE
                : name.startsWith("lectern") ? Blocks.LECTERN : Blocks.FURNACE;
            if (!world.getBlockState(at.above()).is(block)) throw new AssertionError("Missing "+name);
        }
        if (name.equals("target")) {
            var dust = world.getBlockState(at.offset(0,1,2));
            if (!world.getBlockState(at.offset(1,1,2)).is(Blocks.TARGET)
                    || !dust.getValue(RedstoneWireBlock.EAST).getSerializedName().equals("side")
                    || !dust.getValue(RedstoneWireBlock.SOUTH).getSerializedName().equals("none"))
                throw new AssertionError("Target did not redirect dust");
        }
        if (name.equals("wall-torch") && !world.getBlockState(at.offset(1,1,0)).is(Blocks.REDSTONE_WALL_TORCH))
            throw new AssertionError("Wall torch detached");
        parts.add(part);
        failures.put(name,0);
    }

    void sample(ServerLevel world, Probe.Build p, int trial, int tick) {
        String[] fields = p.name.split("_");
        int setting = fields.length==2 ? Integer.parseInt(fields[1]) : 0;
        int phase = trial%8;
        boolean high = trial%2==0;
        int a = high ? 15 : 0, b = 0;
        int expected;
        boolean check = true;
        // The extra two game ticks before the component sees A are external.
        switch (fields[0]) {
            case "repeater" -> expected = high == (tick>=2+2*setting) ? 15 : 0;
            case "wall-torch" -> expected = high == (tick>=4) ? 0 : 15;
            case "target" -> expected = high == (tick>=6) ? 15 : 0;
            case "cake","lectern","furnace" -> expected = setting;
            case "observer","rail" -> expected = tick==4 || tick==5 ? 15 : 0;
            case "piston" -> {
                expected = a;
                check = tick>=10;
            }
            case "bulb" -> {
                int rises = (trial+1)/2 + (high && tick>=4 ? 1 : 0);
                expected = (rises%2)*15;
            }
            case "locked" -> {
                a = (phase==0 || phase==1 || phase==6) ? 15 : 0;
                b = (phase==1 || phase==2 || phase==5 || phase==6) ? 15 : 0;
                expected = phase<=2 ? 15 : 0;
                check = tick>=8;
            }
            case "feedback" -> {
                int n = (trial/8)%15+1;
                a = switch (phase) {case 0 -> n; case 2 -> n-1; case 4 -> 15; default -> 0;};
                b = phase==6 ? 15 : 0;
                expected = phase<4 ? n : phase<6 ? 15 : 0;
                check = tick>=12;
            }
            default -> throw new AssertionError(p.name);
        }
        if (tick==0) {
            p.drive(world,p.a,a);
            p.drive(world,p.b,b);
        }
        if (!check) return;
        int actual = p.read(world,0);
        boolean ok = actual==expected;
        if (p.name.equals("rail") && tick>=2) {
            for (int i=2;i<=10;i++) {
                var rail = world.getBlockState(p.pads.getFirst().west(i));
                ok &= rail.is(Blocks.POWERED_RAIL) && rail.getValue(BlockStateProperties.POWERED)==high;
            }
        }
        if (!ok) {
            errors++;
            if (failures.merge(p.name,1,Integer::sum)<=3)
                System.out.printf("HEXWIRE %s trial=%d tick=%d got=%d expected=%d%n",p.name,trial,tick,actual,expected);
        }
    }

    void tick(GameTestServer server) {
        var world = server.overworld();
        if (time==-100) for (int i=0;i<names.size();i++) {
            BlockPos p = origin(i);
            world.setChunkForced(p.getX()>>4,p.getZ()>>4,true);
        }
        if (time==-50) for (String name : names) load(world,name);
        if (time>=0) for (int i=0;i<parts.size();i++) {
            int trial = time/WINDOW;
            var part = parts.get(trial%2==0 ? i : parts.size()-1-i);
            sample(world,part,trial,time%WINDOW);
        }
        if (++time==trials*WINDOW) {
            System.out.println("HEXWIRE primitive failed samples "+failures);
            if (errors==0 && parts.size()==names.size()) {
                try { Files.writeString(Path.of("verified.txt"),"Verified "+parts.size()+" primitive builds, "+trials+" steps each."); }
                catch (IOException e) { throw new RuntimeException(e); }
            }
            server.halt(false);
        }
    }
}
