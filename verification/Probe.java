import java.nio.file.*;
import java.util.*;

import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.item.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BarrelBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.ComparatorMode;
import net.minecraft.world.level.levelgen.structure.templatesystem.StructurePlaceSettings;
import net.minecraft.world.level.storage.LevelStorageSource;

public class Probe {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var storage = LevelStorageSource.createDefault(Path.of(".")).createAccess("world");
        var packs = ServerPacksSource.createPackRepository(storage);
        MinecraftServer.spin(thread -> {
            var server = GameTestServer.create(thread, storage, packs, Optional.of("hexwire:clock"), false, 1);
            Probe probe = new Probe();
            server.addTickable(() -> probe.tick(server));
            return server;
        });
    }

    static class Build {
        final String name;
        final List<BlockPos> a = new ArrayList<>(), b = new ArrayList<>(), pads = new ArrayList<>();
        int count, repeaters, constants, failures, lastWrong, worst, total;
        final List<Integer> delays = new ArrayList<>();

        Build(String name) { this.name = name; }

        void scan(ServerLevel world, BlockPos origin, int w, int l) {
            for (int z=0; z<l; z++) for (int x=0; x<w; x++) {
                BlockPos pos = origin.offset(x,1,z);
                BlockState state = world.getBlockState(pos);
                if (state.is(Blocks.COMPARATOR)) count++;
                if (state.is(Blocks.REPEATER)) repeaters++;
                if (state.is(Blocks.REDSTONE_WIRE)) pads.add(pos);
                if (state.is(Blocks.BARREL)) {
                    BlockState floor = world.getBlockState(pos.below());
                    if (floor.is(Blocks.CONCRETE.blue())) a.add(pos);
                    if (floor.is(Blocks.CONCRETE.orange())) b.add(pos);
                    if (floor.is(Blocks.SMOOTH_STONE)) {
                        if (AbstractContainerMenu.getRedstoneSignalFromBlockEntity(world.getBlockEntity(pos)) != 15)
                            throw new AssertionError("Missing full barrel at " + pos);
                        constants++;
                    }
                }
            }
            if (a.isEmpty() || b.isEmpty() || pads.size() != (name.endsWith("adder") ? 2 : 1))
                throw new AssertionError("Missing I/O for " + name);
            System.out.printf("HEXWIRE %s %dx%d comparators=%d repeaters=%d inputs=%d/%d full barrels=%d pads=%s%n",
                    name,w,l,count,repeaters,a.size(),b.size(),constants,pads);
        }

        void load(ServerLevel world, BlockPos origin) {
            var template = world.getServer().getStructureTemplateManager()
                    .get(Identifier.parse("hexwire:" + name)).orElseThrow();
            if (!template.placeInWorld(world, origin, origin, new StructurePlaceSettings(), world.getRandom(), 3))
                throw new AssertionError("Placement failed");
            scan(world,origin,template.getSize().getX(),template.getSize().getZ());
        }

        void drive(ServerLevel world, List<BlockPos> inputs, int value) {
            for (var pos : inputs) {
                var barrel = (BarrelBlockEntity)world.getBlockEntity(pos);
                int items = value == 0 ? 0 : (value-1)*1728/14 + 1;
                if (value == 15) items = 1728;
                for (int i=0; i<27; i++) {
                    int n = Math.min(64,items);
                    barrel.setItem(i,n==0 ? ItemStack.EMPTY : new ItemStack(Items.STONE,n));
                    items -= n;
                }
                barrel.setChanged();
                if (AbstractContainerMenu.getRedstoneSignalFromContainer(barrel) != value)
                    throw new AssertionError("Barrel calibration failed at " + value);
            }
        }

        int read(ServerLevel world,int pad) {
            return world.getBlockState(pads.get(pad)).getValue(BlockStateProperties.POWER);
        }

        void sample(ServerLevel world, int x, int y, int elapsed) {
            int sum=x+y;
            boolean ok = pads.size()==1 ? read(world,0)==Math.min(sum,15) :
                    read(world,0)==sum%16 && read(world,1)==(sum>=16?15:0);
            if (!ok) lastWrong=elapsed;
            if (elapsed==WINDOW-1) {
                if (!ok && ++failures <= 4)
                    System.out.printf("HEXWIRE %s mismatch %d+%d got %d,%d%n",name,x,y,read(world,0),
                            pads.size()>1 ? read(world,1) : -1);
                int delay = lastWrong + 1;
                delays.add(delay);
                worst = Math.max(worst,delay);
                total += delay;
            }
        }
    }

    // Reconstruction of the three-subtractor capped addition method.
    // End portal frames provide isolated constant 15 inputs in creative mode.
    static Build reference(ServerLevel world, BlockPos origin) {
        Build build = new Build("reference");
        for (int x=0;x<4;x++) for (int z=0;z<4;z++)
            world.setBlockAndUpdate(origin.offset(x,0,z),Blocks.SMOOTH_STONE.defaultBlockState());
        world.setBlockAndUpdate(origin.offset(1,0,0),Blocks.CONCRETE.blue().defaultBlockState());
        world.setBlockAndUpdate(origin.offset(2,0,0),Blocks.CONCRETE.orange().defaultBlockState());
        var full=Blocks.END_PORTAL_FRAME.defaultBlockState().setValue(EndPortalFrameBlock.HAS_EYE,true);
        world.setBlockAndUpdate(origin.offset(0,1,2),full);
        world.setBlockAndUpdate(origin.offset(3,1,1),full);
        var reader=Blocks.COMPARATOR.defaultBlockState().setValue(ComparatorBlock.FACING,Direction.NORTH);
        var sub=reader.setValue(ComparatorBlock.MODE,ComparatorMode.SUBTRACT);
        for (int x=1;x<=2;x++) {
            world.setBlockAndUpdate(origin.offset(x,1,0),Blocks.BARREL.defaultBlockState());
            world.setBlockAndUpdate(origin.offset(x,1,1),reader);
            world.setBlockAndUpdate(origin.offset(x,1,2),sub.setValue(ComparatorBlock.FACING,Direction.WEST));
        }
        world.setBlockAndUpdate(origin.offset(3,1,2),sub);
        world.setBlockAndUpdate(origin.offset(3,1,3),Blocks.REDSTONE_WIRE.defaultBlockState());
        build.scan(world,origin,4,4);
        return build;
    }

    static final int WINDOW=36;
    final List<Build> builds = new ArrayList<>();
    final List<Integer> order = new ArrayList<>();
    int time=-60;

    void compare(int baseline, int candidate) {
        Build old = builds.get(baseline), current = builds.get(candidate);
        int quicker = 0, slower = 0;
        for (int i=0; i<order.size(); i++) {
            int diff = current.delays.get(i) - old.delays.get(i);
            if (diff < 0) quicker++;
            if (diff > 0) slower++;
        }
        System.out.printf("HEXWIRE %s vs %s faster=%d same=%d slower=%d%n",
                current.name, old.name, quicker, order.size()-quicker-slower, slower);
    }

    void tick(GameTestServer server) {
        var world=server.overworld();
        if (time==-60) {
            for (int cx=4;cx<=8;cx++) world.setChunkForced(cx,4,true);
            for (int i=0;i<256;i++) order.add(i);
            Collections.shuffle(order,new Random(437));
            List<Integer> second=new ArrayList<>(order);
            Collections.shuffle(second,new Random(438));
            order.addAll(second);
        }
        if (time==-40) {
            builds.add(reference(world,new BlockPos(65,64,65)));
            for (String id : List.of("old_sat_add","sat_add","old_adder","adder")) {
                Build build=new Build(id);
                build.load(world,new BlockPos(64+builds.size()*16,64,64));
                builds.add(build);
            }
        }
        if (time>=0) {
            int row=time/WINDOW, elapsed=time%WINDOW;
            int value=order.get(row), x=value/16, y=value%16;
            for (int i=0; i<builds.size(); i++) {
                Build build=builds.get(row%2==0?i:builds.size()-1-i);
                if (elapsed==0) {
                    build.lastWrong=-1;
                    build.drive(world,build.a,x);
                    build.drive(world,build.b,y);
                }
                build.sample(world,x,y,elapsed);
            }
        }
        if (++time==WINDOW*order.size()) {
            int errors=0;
            for (Build b:builds) {
                System.out.printf(Locale.ROOT,"HEXWIRE %s failures=%d/%d worst=%d mean=%.3f game ticks%n",
                        b.name,b.failures,order.size(),b.worst,(double)b.total/order.size());
                errors+=b.failures;
            }
            if (errors==0) {
                compare(0,2);
                compare(1,2);
                compare(3,4);
                try {Files.writeString(Path.of("verified.txt"),"Verified 256 input pairs in two orders per build.");}
                catch (Exception e) {throw new RuntimeException(e);}
            }
            server.halt(false);
        }
    }
}
