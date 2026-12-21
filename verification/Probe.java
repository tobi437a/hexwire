import java.nio.file.*;
import java.io.IOException;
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
        if (WORD) WordProbe.prepare("product");
        if (IMPORTS) for (String id : IMPORTED) WordProbe.prepare(id);
        var storage = LevelStorageSource.createDefault(Path.of(".")).createAccess("world");
        var packs = ServerPacksSource.createPackRepository(storage);
        MinecraftServer.spin(thread -> {
            var server = GameTestServer.create(thread, storage, packs, Optional.of("hexwire:clock"), false, 1);
            boolean stress = Arrays.asList(args).contains("--stress");
            if (Files.exists(Path.of("instant.txt"))) {
                var probe = new InstantProbe(stress);
                server.addTickable(() -> probe.tick(server));
            } else if (PRIMITIVES) {
                var probe = new PrimitiveProbe(stress);
                server.addTickable(() -> probe.tick(server));
            } else if (WORD) {
                var probe = new WordProbe(stress);
                server.addTickable(() -> probe.tick(server));
            } else {
                var probe = new Probe(stress);
                server.addTickable(() -> probe.tick(server));
            }
            return server;
        });
    }

    static class Build {
        final String name;
        final List<String> tables;
        final List<BlockPos> a = new ArrayList<>(), b = new ArrayList<>(), c = new ArrayList<>(), d = new ArrayList<>(), pads = new ArrayList<>();
        final List<BlockPos> signals = new ArrayList<>();
        StringBuilder trace;
        int tracePads;
        final List<Rail> rails = new ArrayList<>();
        boolean wireDriven, threeInput;
        int count, repeaters, torches, constants, failures, lastWrong, worst, total;
        int glitchTrials, extraChanges, changes;
        int[] start, previous;
        final List<Integer> delays = new ArrayList<>();

        Build(String name) {
            this.name = name;
            try {
                tables = name.equals("custom") ? Files.readAllLines(Path.of("custom.hex")) : List.of();
            } catch (IOException e) {
                throw new IllegalStateException(e);
            }
        }

        void attachWireDriver(ServerLevel world, BlockPos origin, int w, int l, BlockPos pos, List<BlockPos> target) {
            int rx = pos.getX() - origin.getX(), rz = pos.getZ() - origin.getZ();
            List<Direction> dirs = new ArrayList<>();
            if (rx == 0) dirs.add(Direction.WEST);
            if (rx == w - 1) dirs.add(Direction.EAST);
            if (rz == 0) dirs.add(Direction.NORTH);
            if (rz == l - 1) dirs.add(Direction.SOUTH);
            for (Direction d : dirs) {
                BlockPos cmp = pos.relative(d);
                BlockPos brl = cmp.relative(d);
                if (!world.getBlockState(cmp).isAir() || !world.getBlockState(brl).isAir()) continue;
                attachReader(world,pos,d,target);
                return;
            }
            throw new AssertionError("Cannot attach external wire driver to " + pos + " for " + name);
        }

        void attachReader(ServerLevel world, BlockPos pos, Direction d, List<BlockPos> target) {
            BlockPos cmp = pos.relative(d), brl = cmp.relative(d);
            world.setBlockAndUpdate(cmp.below(), Blocks.SMOOTH_STONE.defaultBlockState());
            world.setBlockAndUpdate(brl.below(), Blocks.SMOOTH_STONE.defaultBlockState());
            world.setBlockAndUpdate(cmp, Blocks.COMPARATOR.defaultBlockState()
                    .setValue(ComparatorBlock.FACING, d));
            world.setBlockAndUpdate(brl, Blocks.BARREL.defaultBlockState());
            target.add(brl);
            wireDriven = true;
        }

        void scan(ServerLevel world, BlockPos origin, int w, int h, int l) {
            for (int y=0; y<h; y++) for (int z=0; z<l; z++) for (int x=0; x<w; x++) {
                BlockPos pos = origin.offset(x,y,z);
                BlockState state = world.getBlockState(pos);
                BlockState floor = world.getBlockState(pos.below());
                if (trace != null) {
                    String kind = state.is(Blocks.COMPARATOR) ? "c" : state.is(Blocks.REPEATER) ? "r"
                        : (state.is(Blocks.REDSTONE_TORCH) || state.is(Blocks.REDSTONE_WALL_TORCH)) ? "t"
                        : state.is(Blocks.SMOOTH_STONE_SLAB) ? "s"
                        : state.is(Blocks.REDSTONE_WIRE) ? (floor.is(Blocks.GOLD_BLOCK) ? "p" : "w") : null;
                    if (kind != null) {
                        if (!trace.isEmpty()) trace.append(' ');
                        if (state.is(Blocks.SMOOTH_STONE_SLAB)) {
                            if (!state.getValue(SlabBlock.TYPE).getSerializedName().equals("top")
                                    || state.getValue(SlabBlock.WATERLOGGED))
                                throw new AssertionError("Expected a dry top slab at " + pos);
                        } else signals.add(pos);
                        trace.append(kind).append(',').append(x).append(',').append(y).append(',').append(z);
                        if (state.is(Blocks.REDSTONE_WIRE)) {
                            for (var arm : List.of(RedstoneWireBlock.NORTH, RedstoneWireBlock.SOUTH,
                                    RedstoneWireBlock.WEST, RedstoneWireBlock.EAST))
                                trace.append(state.getValue(arm).getSerializedName().charAt(0));
                        }
                    }
                }
                if (state.is(Blocks.COMPARATOR)) count++;
                if (state.is(Blocks.REPEATER)) repeaters++;
                if (state.is(Blocks.REDSTONE_TORCH) || state.is(Blocks.REDSTONE_WALL_TORCH)) torches++;
                if (state.is(Blocks.REDSTONE_WIRE) && floor.is(Blocks.GOLD_BLOCK))
                    pads.add(pos);
                if (state.is(Blocks.BARREL)) {
                    if (floor.is(Blocks.CONCRETE.blue())) a.add(pos);
                    if (floor.is(Blocks.CONCRETE.orange())) b.add(pos);
                    if (floor.is(Blocks.CONCRETE.lime())) c.add(pos);
                    if (floor.is(Blocks.SMOOTH_STONE)) {
                        if (trace == null && !WORD && !ROM && !name.endsWith("_range") && !name.equals("custom") && AbstractContainerMenu.getRedstoneSignalFromBlockEntity(world.getBlockEntity(pos)) != 15)
                            throw new AssertionError("Missing full barrel at " + pos);
                        constants++;
                    }
                }
                if (state.is(Blocks.SMOOTH_STONE)) {
                    if (floor.is(Blocks.CONCRETE.blue())) attachWireDriver(world, origin, w, l, pos, a);
                    if (floor.is(Blocks.CONCRETE.orange())) attachWireDriver(world, origin, w, l, pos, b);
                    if (floor.is(Blocks.CONCRETE.magenta())) attachWireDriver(world, origin, w, l, pos, d);
                    if (floor.is(Blocks.CONCRETE.lime())) attachWireDriver(world, origin, w, l, pos, c);
                }
            }
            if (PRIMITIVES) {
                if (pads.size()!=1) throw new AssertionError("Missing pad on " + name);
                return;
            }
            if (ALU && (!wireDriven || a.size()!=1 || b.size()!=1 || c.size()!=1 || d.size()!=1))
                throw new AssertionError("Expected A, B, C and D once each on " + name);
            boolean tiled2 = !CCA && name.startsWith("tiled2_");
            if (name.startsWith("select_") && (!wireDriven || a.size()!=1 || b.size()!=1 || c.size()!=1))
                throw new AssertionError("Expected three single wire inputs on " + name);
            threeInput = !c.isEmpty() || (!tables.isEmpty() && tables.get(0).length() == 512)
                    || name.contains("full_");
            boolean twoOutputs = name.equals("rom_product") || name.equals("abs_equal") || name.equals("route_branch") || name.endsWith("adder") || name.endsWith("subtractor") || name.endsWith("split_add")
                    || name.endsWith("sort") || name.equals("overflow");
            int outputs = tiled2 ? (threeInput ? 3 : 2)
                    : (tables.isEmpty() ? (twoOutputs ? 2 : 1) : tables.size());
            if (WORD) outputs=4;
            if (CCA) {
                boolean cancel = name.startsWith("cca");
                int digits = Character.digit(name.charAt(cancel ? 3 : 5),10);
                outputs = digits + 1;
                if (a.size()!=digits || b.size()!=digits || c.size()!=1 || !wireDriven)
                    throw new AssertionError("Unexpected multi-digit ports on " + name);
                // The carry pad precedes the highest sum on the top deck.
                if (cancel) {
                    Collections.swap(pads,digits-1,digits);
                    rails.add(new Rail(origin, digits, true));
                    rails.add(new Rail(origin, digits, false));
                }
            }
            if (trace != null) {
                outputs = tracePads;
                trace.append('\n');
            }
            if (pads.size() != outputs || (tables.isEmpty() && (a.isEmpty() || (trace == null && !name.endsWith("_range") && !name.equals("rom_remap") && b.isEmpty()))))
                throw new AssertionError("Missing I/O for " + name);
            if (tiled2) {
                if (a.size() != 2 || b.size() != 2 || (threeInput ? c.size() != 1 : !c.isEmpty()))
                    throw new AssertionError("Unexpected tiled2 I/O counts for " + name);
            } else if (!WORD && !CCA && !name.startsWith("old_") && !name.startsWith("reference") && !name.equals("v2_adder")
                    && (a.size()>1 || b.size()>1 || c.size()>1))
                throw new AssertionError("Expected one shared input per variable");
            System.out.printf("HEXWIRE %s %dx%dx%d comparators=%d repeaters=%d torches=%d inputs=%d/%d/%d%s%s fixed barrels=%d pads=%s%n",
                    name,w,h,l,count,repeaters,torches,a.size(),b.size(),c.size(),ALU ? "/"+d.size() : "",wireDriven ? "(wire)" : "",constants,pads);
        }

        void load(ServerLevel world, BlockPos origin) {
            boolean wired = name.equals("wired_adder");
            var template = world.getServer().getStructureTemplateManager()
                    .get(Identifier.parse("hexwire:" + (wired ? "v4_adder" : name))).orElseThrow();
            if (name.equals("route_branch")) {
                for (int y=0;y<4;y++) world.setBlockAndUpdate(origin.offset(12,y,3),Blocks.STONE.defaultBlockState());
            }
            if (!template.placeInWorld(world, origin, origin, new StructurePlaceSettings(), world.getRandom(), 3))
                throw new AssertionError("Placement failed");
            scan(world,origin,template.getSize().getX(),template.getSize().getY(),template.getSize().getZ());
            if (name.equals("route_difference")) {
                if (!pads.equals(List.of(origin.offset(11,3,4))) || !a.equals(List.of(origin.offset(-2,2,2)))
                        || !b.equals(List.of(origin.offset(-2,2,6)))) throw new AssertionError("Moved difference ports");
            }
            if (name.equals("route_branch")) {
                if (!pads.equals(List.of(origin.offset(9,2,0),origin.offset(16,2,6))))
                    throw new AssertionError("Moved branch ports");
                for (int y=0;y<4;y++) if (!world.getBlockState(origin.offset(12,y,3)).is(Blocks.STONE))
                    throw new AssertionError("Replaced existing stone");
            }
            if (name.equals("tiled2_route_difference")) {
                if (!pads.equals(List.of(origin.offset(4,3,11),origin.offset(4,9,11))))
                    throw new AssertionError("Moved stacked ports");
                for (BlockPos pad : pads) {
                    world.setBlockAndUpdate(pad.south().below(),Blocks.SMOOTH_STONE.defaultBlockState());
                    world.setBlockAndUpdate(pad.south(),Blocks.COMPARATOR.defaultBlockState()
                            .setValue(ComparatorBlock.FACING,Direction.NORTH));
                }
            }
            if (wired) {
                // Read the carry's gold support from the east, under the
                // conductor. Measure the external dust instead of the pad.
                var tap = pads.get(1).below().east();
                world.setBlockAndUpdate(tap.below(),Blocks.SMOOTH_STONE.defaultBlockState());
                world.setBlockAndUpdate(tap,Blocks.REPEATER.defaultBlockState()
                        .setValue(RepeaterBlock.FACING,Direction.WEST));
                world.setBlockAndUpdate(tap.east().below(),Blocks.SMOOTH_STONE.defaultBlockState());
                world.setBlockAndUpdate(tap.east(),Blocks.REDSTONE_WIRE.defaultBlockState());
                pads.set(1,tap.east());
                System.out.printf("HEXWIRE %s adds one repeater and external carry dust at %s%n",name,tap.east());
            }
        }

        void drive(ServerLevel world, List<BlockPos> inputs, int value) {
            for (var pos : inputs) {
                var barrel = (BarrelBlockEntity)world.getBlockEntity(pos);
                // Changing an unrelated input must not wake a stale circuit.
                if (AbstractContainerMenu.getRedstoneSignalFromContainer(barrel) == value) continue;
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

        int slice1A(int x, int y, int row) {
            if (name.startsWith("tiled2_full_")) return (row % 2 == 0) ? (x + 5) % 16 : (x * 7 + 3) % 16;
            return 15 - x;
        }

        int slice1B(int x, int y, int row) {
            if (name.equals("tiled2_full_adder")) return (row % 2 == 0) ? 15 - ((x + 5) % 16) : (y * 5 + 11) % 16;
            if (name.equals("tiled2_full_subtractor")) return (row % 2 == 0) ? (x + 5) % 16 : (y * 5 + 11) % 16;
            return (y + 7) % 16;
        }

        void sample(ServerLevel world, int x, int y, int cin, int row, int elapsed) {
            if (trace != null) {
                if (elapsed == 0) trace.append(cin*256 + x*16 + y).append(' ');
                for (BlockPos pos : signals) {
                    BlockState state = world.getBlockState(pos);
                    int value = state.is(Blocks.REDSTONE_WIRE) ? state.getValue(BlockStateProperties.POWER)
                            : (state.is(Blocks.REDSTONE_TORCH) || state.is(Blocks.REDSTONE_WALL_TORCH)) ? (state.getValue(BlockStateProperties.LIT) ? 15 : 0)
                            : world.getSignal(pos, state.getValue(ComparatorBlock.FACING));
                    trace.append(Character.forDigit(value, 16));
                }
                if (elapsed == WINDOW-1) trace.append('\n');
                return;
            }
            // External comparators take two ticks before driving the port.
            if (name.equals("route_flag") && elapsed>=18 && read(world,0)!=(x+y>=16 ? 11 : 0))
                throw new AssertionError("Carry missed its strength or deadline");
            if (name.equals("route_difference") && elapsed>=10 && read(world,0)!=Math.max(0,x-y))
                throw new AssertionError("Difference missed its 8-tick deadline");
            if (name.equals("route_branch") && ((elapsed>=14 && read(world,0)!=Math.max(x,y))
                    || (elapsed>=22 && read(world,1)!=Math.max(0,x-y))))
                throw new AssertionError("Branch missed an output deadline");
            int sum = x + y + cin;
            int first = read(world,0);
            int idx = cin * 256 + 16*x + y;
            int x1 = slice1A(x, y, row), y1 = slice1B(x, y, row);
            String function = name.startsWith("low_") ? name.substring(4) : name;
            boolean ok = switch (function.startsWith("auto_") ? function.substring(5) : function) {
                case "alu_small", "alu_low" -> first == switch (cin) {
                    case 0 -> Math.max(0,x-y);
                    case 1 -> 0;
                    case 2 -> Math.min(15,x+y);
                    default -> y;
                };
                case "alu_mix", "alu_mix_opt", "alu_mix_low", "import_original", "import_fast", "import_low" -> first == switch (cin) {
                    case 0 -> Math.min(15,x+y);
                    case 1 -> Math.max(0,x-y);
                    case 2 -> Math.min(x,y);
                    default -> Math.max(x,y);
                };
                case "alu_arith", "alu_arith_low" -> first == switch (cin) {
                    case 0 -> Math.max(0,x-y);
                    case 1 -> Math.min(15,x+y);
                    case 2 -> Math.max(0,15-x-y);
                    default -> 15-Math.max(0,x-y);
                };
                case "alu_bus" -> first == switch (cin) {
                    case 0 -> Math.max(x,y);
                    case 1 -> y;
                    case 2 -> x;
                    default -> 0;
                };
                case "select_mux" -> first == (cin==0 ? x : y);
                case "select_abs" -> first == (cin==0 ? Math.max(0,x-y) : Math.abs(x-y));
                case "select_min" -> first == (cin==0 ? Math.min(x,y) : Math.max(x,y));
                case "select_sat", "select_sat_free" -> first == (cin==0 ? Math.max(0,x-y) : Math.min(15,x+y));
                case "select_wrap" -> first == Math.floorMod(cin==0 ? x+y : x-y,16);
                case "route_flag" -> first == (x+y>=16 ? 11 : 0);
                case "route_difference" -> first == Math.max(0,x-y);
                case "route_branch" -> first == Math.max(x,y) && read(world,1) == Math.max(0,x-y);
                case "equal" -> first == (x==y ? 15 : 0);
                case "unequal" -> first == (x!=y ? 15 : 0);
                case "within_two" -> first == (Math.abs(x-y)<=2 ? 15 : 0);
                case "standing_range","survival_range" -> first == (x>=3 && x<=8 ? 15 : 0);
                case "in_range" -> first == (x>=3 && x<=9 ? 15 : 0);
                case "abs_equal" -> first == Math.abs(x-y) && read(world,1) == (x==y ? 15 : 0);
                case "rom_remap" -> first == Character.digit("0B371F95AD268E4C".charAt(x),16);
                case "rom_product" -> first == (x*y)%16 && read(world,1) == (x*y)/16;
                case "rom_xor" -> first == (x^y);
                case "min", "old_min", "v1_min", "wire_min" -> first == Math.min(x,y);
                case "max", "old_max", "stack_max" -> first == Math.max(x,y);
                case "abs", "old_abs", "v1_abs", "stack_abs", "wire_abs" -> first == Math.abs(x-y);
                case "carry", "v1_low_carry", "old_carry", "fast_carry", "wire_carry", "v1_wire_carry", "v2_wire_carry", "tile_carry" ->
                    first == (x+y>=16?15:0);
                case "sort", "v1_sort", "wire_sort" -> first == Math.min(x,y) && read(world,1) == Math.max(x,y);
                case "overflow" -> first == (x+y>=16?15:0) && read(world,1) == Math.max(0,x+y-16);
                case "subtractor", "wire_subtractor", "compact_subtractor", "shallow_subtractor", "v1_shallow_subtractor" ->
                    first == Math.floorMod(x-y,16) && read(world,1) == (x<y?15:0);
                case "full_carry", "wire_full_carry" -> first == (sum>=16?15:0);
                case "full_borrow", "wire_full_borrow" -> first == (x < y + cin ? 15 : 0);
                case "full_adder", "stack_full_adder", "wire_full_adder", "flow_full_adder", "tile_full_adder" ->
                    first == sum%16 && read(world,1) == (sum>=16?15:0);
                case "full_subtractor", "v1_full_subtractor", "stack_full_subtractor", "wire_full_subtractor", "tile_full_subtractor" ->
                    first == Math.floorMod(x-y-cin,16) && read(world,1) == (x < y + cin ? 15 : 0);
                case "tiled2_route_difference" -> {
                    int lo = Math.max(0,x-y), hi = Math.max(0,x1-y1);
                    boolean ready = first == lo && read(world,1) == hi;
                    if (elapsed>=10 && !ready) throw new AssertionError("Stack missed an 8-tick deadline");
                    if (elapsed>=12 && (world.getSignal(pads.get(0).south(),Direction.NORTH)!=lo
                            || world.getSignal(pads.get(1).south(),Direction.NORTH)!=hi))
                        throw new AssertionError("Incorrect external comparator reading");
                    yield ready;
                }
                case "tiled2_carry" ->
                    first == (x+y>=16?15:0) && read(world,1) == (x1+y1>=16?15:0);
                case "tiled2_abs" ->
                    first == Math.abs(x-y) && read(world,1) == Math.abs(x1-y1);
                case "tiled2_full_adder" -> {
                    int c1 = sum >= 16 ? 1 : 0;
                    int sum1 = x1 + y1 + c1;
                    yield first == sum%16 && read(world,1) == sum1%16 && read(world,2) == (sum1>=16?15:0);
                }
                case "tiled2_full_subtractor" -> {
                    int b1 = x < y + cin ? 1 : 0;
                    yield first == Math.floorMod(x-y-cin,16) && read(world,1) == Math.floorMod(x1-y1-b1,16)
                            && read(world,2) == (x1 < y1 + b1 ? 15 : 0);
                }
                case "custom" -> {
                    int rowIdx = tables.get(0).length() >= 512 ? idx : 16*x + y;
                    yield first == Character.digit(tables.get(0).charAt(rowIdx),16)
                        && (tables.size()==1 || read(world,1) == Character.digit(tables.get(1).charAt(rowIdx),16));
                }
                case "reference", "sat_add", "old_sat_add", "v2_sat_add", "wire_sat_add" -> first == Math.min(x+y,15);
                case "split_add", "v1_split_add", "wire_split_add" ->
                    first == Math.min(x+y,15) && read(world,1) == Math.max(0,x+y-15);
                default -> {
                    if (!name.endsWith("adder")) throw new AssertionError("Missing oracle for " + name);
                    yield first == (x+y)%16 && read(world,1) == (x+y>=16?15:0);
                }
            };
            measure(world, x, y, cin, elapsed, ok);
        }

        void beginTrial(ServerLevel world) {
            lastWrong = -1;
            changes = 0;
            if (start == null) {
                start = new int[pads.size()];
                previous = new int[pads.size()];
            }
            for (int i=0; i<pads.size(); i++) start[i] = previous[i] = read(world,i);
        }

        void measure(ServerLevel world, int x, int y, int cin, int elapsed, boolean ok) {
            for (int i=0; i<pads.size(); i++) {
                int value = read(world,i);
                if (previous[i] != value) changes++;
                previous[i] = value;
            }
            if (!ok) lastWrong=elapsed;
            if (elapsed==WINDOW-1) {
                // Allow one change per pad whose endpoints differ, regardless of skew.
                for (int i=0; i<pads.size(); i++) if (start[i] != previous[i]) changes--;
                if (changes > 0) glitchTrials++;
                extraChanges += changes;
                if (!ok && ++failures <= 4)
                    System.out.printf("HEXWIRE %s mismatch %d,%d,c=%d got %d,%d%n",name,x,y,cin,read(world,0),
                            pads.size()>1 ? read(world,1) : -1);
                int raw = lastWrong + 1;
                // Subtract the 2-tick external testbench comparator for wire-driven builds.
                int delay = wireDriven ? Math.max(0, raw - 2) : raw;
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
        world.setBlockAndUpdate(origin.offset(3,0,3),Blocks.GOLD_BLOCK.defaultBlockState());
        world.setBlockAndUpdate(origin.offset(3,1,3),Blocks.REDSTONE_WIRE.defaultBlockState());
        build.scan(world,origin,4,2,4);
        return build;
    }

    // Independent reconstruction of the two-branch method in r/redstone
    // rvzxjy and 1ubth9x. The published descriptions give the arithmetic,
    // not these coordinates. Keep the two dust paths electrically isolated.
    static Build referenceAdder(ServerLevel world, BlockPos origin) {
        Build build = new Build("reference_adder");
        class Board {
            void put(int x, int z, BlockState state) {
                var p = origin.offset(x+4,0,z+3);
                world.setBlockAndUpdate(p,Blocks.SMOOTH_STONE.defaultBlockState());
                world.setBlockAndUpdate(p.above(),state);
            }
            void input(int x, int z, boolean a) {
                put(x,z,Blocks.BARREL.defaultBlockState());
                world.setBlockAndUpdate(origin.offset(x+4,0,z+3),
                    (a ? Blocks.CONCRETE.blue() : Blocks.CONCRETE.orange()).defaultBlockState());
            }
            void output(int x, int z) {
                put(x,z,Blocks.REDSTONE_WIRE.defaultBlockState());
                world.setBlockAndUpdate(origin.offset(x+4,0,z+3),Blocks.GOLD_BLOCK.defaultBlockState());
            }
        }
        Board b = new Board();
        var full=Blocks.END_PORTAL_FRAME.defaultBlockState().setValue(EndPortalFrameBlock.HAS_EYE,true);
        var read=Blocks.COMPARATOR.defaultBlockState();
        var sub=read.setValue(ComparatorBlock.MODE,ComparatorMode.SUBTRACT);
        // 15 - max(15-A-B, carry)
        b.put(-1,-3,full);
        for (int z=-2; z<=-1; z++) {
            b.input(-3,z,z==-2);
            b.put(-2,z,read.setValue(ComparatorBlock.FACING,Direction.WEST));
            b.put(-1,z,sub.setValue(ComparatorBlock.FACING,Direction.NORTH));
        }
        b.put(-2,0,full);
        b.put(-1,0,sub.setValue(ComparatorBlock.FACING,Direction.WEST));
        b.output(0,0);
        // Carry from B - (15-A), also connected to the second side of the final inverter.
        b.output(-1,1);
        b.put(-1,2,Blocks.REPEATER.defaultBlockState().setValue(RepeaterBlock.FACING,Direction.SOUTH));
        b.put(-1,3,sub.setValue(ComparatorBlock.FACING,Direction.SOUTH));
        b.input(-1,4,false);
        b.put(-2,3,sub.setValue(ComparatorBlock.FACING,Direction.WEST));
        b.put(-3,3,full);
        b.put(-2,4,read.setValue(ComparatorBlock.FACING,Direction.SOUTH));
        b.input(-2,5,true);
        // Excess reaches the output through two dust pieces, losing one strength.
        b.put(1,0,Blocks.REDSTONE_WIRE.defaultBlockState());
        b.put(2,0,sub.setValue(ComparatorBlock.FACING,Direction.EAST));
        b.input(3,0,false);
        b.put(2,-1,sub.setValue(ComparatorBlock.FACING,Direction.NORTH));
        b.put(2,-2,full);
        b.put(3,-1,read.setValue(ComparatorBlock.FACING,Direction.EAST));
        b.input(4,-1,true);
        build.scan(world,origin.offset(1,0,0),8,2,9);
        return build;
    }

    static final boolean PRIMITIVES = Files.exists(Path.of("primitives.txt"));
    static final boolean WORD = Files.exists(Path.of("product.litematic"));
    static final boolean ROM = Files.exists(Path.of("rom.txt"));
    static final boolean ALU = Files.exists(Path.of("alu.txt"));
    static final boolean IMPORTS = Files.exists(Path.of("import_original.litematic"));
    static final List<String> IMPORTED = List.of("import_original","import_fast","import_low");
    static final List<String> ALUS = List.of("alu_small","alu_low","alu_bus","alu_arith","alu_arith_low","alu_mix","alu_mix_opt","alu_mix_low");
    // The mixed ALUs span two chunks, as can the external drivers.
    static int aluX(int index) { return 68 + 16 * (index + Math.max(0, index - 5)); }
    static final boolean CCA = Files.exists(Path.of("cca.txt"));
    static final int WINDOW = ROM ? 240 : CCA || ALU ? 72 : 36;
    // Independently check both glass ladders against the live repeater
    // outputs, including during transitions, at game-tick resolution.
    static class Rail {
        final BlockPos[] dust, drivers;

        Rail(BlockPos origin, int digits, boolean generate) {
            dust = new BlockPos[4*digits-1];
            drivers = new BlockPos[dust.length];
            for (int i=0; i<dust.length; i++) {
                int z = generate ? 4 + i%2 : 3 - i%2;
                dust[i] = origin.offset(generate ? 7 : 8, i+1, z);
                if (generate ? (i==0 || i%4==2) : i%4==1) drivers[i] = dust[i].west();
            }
        }

        void check(ServerLevel world) {
            int strength = 0;
            for (int i=0; i<dust.length; i++) {
                strength = Math.max(0,strength-1);
                if (drivers[i]!=null && world.getBlockState(drivers[i]).getValue(RepeaterBlock.POWERED))
                    strength = 15;
                int actual = world.getBlockState(dust[i]).getValue(BlockStateProperties.POWER);
                if (actual != strength)
                    throw new AssertionError("Carry rail at " + dust[i] + " expected " + strength + " got " + actual);
            }
        }
    }

    record Word(int a, int b, int cin) {
        void trial(ServerLevel world, Build build, int elapsed) {
            int digits = build.a.size();
            int mask = (1 << (4 * digits)) - 1;
            if (elapsed == 0) {
                build.beginTrial(world);
                for (int i=0; i<digits; i++) {
                    build.drive(world,List.of(build.a.get(i)),(a >> (4*i)) & 15);
                    build.drive(world,List.of(build.b.get(i)),(b >> (4*i)) & 15);
                }
                build.drive(world,build.c,15*cin);
            }
            for (Rail rail : build.rails) rail.check(world);
            int sum = (a & mask) + (b & mask) + cin;
            boolean ok = build.read(world,digits) == (sum > mask ? 15 : 0);
            for (int i=0; i<digits; i++) ok &= build.read(world,i) == ((sum >> (4*i)) & 15);
            build.measure(world,a & mask,b & mask,cin,elapsed,ok);
        }
    }

    final List<Word> words = new ArrayList<>();
    final List<Build> builds = new ArrayList<>();
    final List<Integer> order = new ArrayList<>();
    final List<Integer> order3 = new ArrayList<>();
    final boolean record = Files.exists(Path.of("probes.txt"));
    int time=ROM ? -300 : -60;

    int trials() { return CCA ? words.size() : order.size(); }

    Probe(boolean stress) {
        if (CCA) {
            var random = new Random(442);
            for (int i=0; i<(stress?2016:512); i++) {
                int a = random.nextInt(65536), b = random.nextInt(65536);
                int cin = random.nextInt(2);
                // Alternating Cin through all four propagates, then force a
                // generate or cancel at each possible position below a run.
                if (i%8 < 2) {
                    if (i%8 == 1) a = words.get(i-1).a;
                    b = 65535-a;
                    cin = i%2;
                } else if (i%8 < 6) {
                    int shift = 4*(i%8-2);
                    a = (a & ~(15 << shift)) | (8 << shift);
                    b = (65535-a) + ((i/8%2 == 0 ? 1 : -1) << shift);
                    cin = i/8%2;
                }
                words.add(new Word(a,b,cin));
            }
            return;
        }
        if (ALU) {
            for (int i=0;i<1024;i++) order.add(i);
            Collections.shuffle(order,new Random(443));
            // Euler circuit through all twelve directed changes of mode,
            // including both-bit flips, at each fixed operand pair.
            if (stress) for (int ab=0;ab<256;ab++)
                for (int op : new int[]{0,1,2,3,0,2,1,3,2,0,3,1,0}) order.add(256*op+ab);
            return;
        }
        for (int i=0;i<256;i++) order.add(i);
        Collections.shuffle(order,new Random(437));
        List<Integer> second=new ArrayList<>(order);
        Collections.shuffle(second,new Random(438));
        order.addAll(second);
        for (int i=0;i<512;i++) order3.add(i);
        Collections.shuffle(order3,new Random(439));
        if (stress) {
            // Every transition from a sum of 15 to 16 and back.
            for (int a=0; a<16; a++) {
                int below=16*a + (15-a);
                order.add(below);
                for (int b=1; b<16; b++) {
                    order.add(16*b + (16-b));
                    order.add(below);
                }
            }
            // Sweep one barrel while the other stays constant.
            for (int fixed=0; fixed<16; fixed++) {
                for (int x=0; x<16; x++) order.add(16*fixed+x);
                for (int x=15; x>=0; x--) order.add(16*x+fixed);
            }
            // Cross from A = B to A = B - 1 and back for every combination.
            for (int a=0; a<16; a++) {
                int equal=16*a+a;
                order.add(equal);
                for (int b=1; b<16; b++) {
                    order.add(16*(b-1)+b);
                    order.add(equal);
                }
            }
            // Second full 512 pass + carry/borrow Cin toggle stress to match order.size() (2,016).
            List<Integer> second3 = new ArrayList<>(order3);
            Collections.shuffle(second3, new Random(440));
            order3.addAll(second3);
            for (int a=0; a<16; a++) {
                int sum15 = 16*a + (15-a);
                order3.add(sum15);
                order3.add(256 + sum15);
                order3.add(sum15);
                int eq = 16*a + a;
                order3.add(eq);
                order3.add(256 + eq);
                order3.add(eq);
            }
            Random rng3 = new Random(441);
            while (order3.size() < order.size()) order3.add(rng3.nextInt(512));
        }
    }

    Build find(String name) {
        return builds.stream().filter(b -> b.name.equals(name)).findFirst().orElseThrow();
    }

    void compare(String baseline, String candidate, String... otherOutputs) {
        Build current = find(candidate);
        var sources = new ArrayList<Build>();
        sources.add(find(baseline));
        for (String name : otherOutputs) sources.add(find(name));
        int quicker = 0, slower = 0, total = 0, peak = 0;
        for (int i=0; i<trials(); i++) {
            int ready = 0;
            for (Build b : sources) ready = Math.max(ready,b.delays.get(i));
            total += ready;
            peak = Math.max(peak,ready);
            int diff = current.delays.get(i) - ready;
            if (diff < 0) quicker++;
            if (diff > 0) slower++;
        }
        String label = String.join("+",sources.stream().map(b -> b.name).toList());
        System.out.printf(Locale.ROOT,"HEXWIRE %s vs %s faster=%d same=%d slower=%d baseline_mean=%.3f baseline_peak=%d%n",
                current.name, label, quicker, trials()-quicker-slower, slower, (double)total/trials(), peak);
    }

    void tick(GameTestServer server) {
        var world=server.overworld();
        if (time==-300 && ROM) {
            for (int cx=4;cx<=18;cx++) for (int cz=4;cz<=7;cz++) world.setChunkForced(cx,cz,true);
        } else if (time==-60 && ALU) {
            boolean custom = Files.exists(Path.of("custom.hex"));
            int end = aluX(ALUS.size() + (IMPORTS ? IMPORTED.size() : 0)) + (custom ? 50 : -1);
            for (int cx=4;cx<=end/16;cx++)
                for (int cz=4;cz<=(custom ? 7 : 5);cz++) world.setChunkForced(cx,cz,true);
        } else if (time==-60 && CCA) {
            for (int cx=4;cx<=16;cx++) world.setChunkForced(cx,4,true);
        } else if (time==-60 && record) {
            try {
                int count = Files.readAllLines(Path.of("probes.txt")).size();
                for (int i=0; i<count; i++) world.setChunkForced(4+i,4,true);
            } catch (IOException e) { throw new IllegalStateException(e); }
        } else if (time==-60 && !ROM) {
            for (int cx=17;cx<=18;cx++) world.setChunkForced(cx,6,true);
            for (int cx=4;cx<=16;cx++) {
                world.setChunkForced(cx,4,true);
                world.setChunkForced(cx,6,true);
                world.setChunkForced(cx,10,true);
                world.setChunkForced(cx,11,true);
                world.setChunkForced(cx,12,true);
                world.setChunkForced(cx,13,true);
                if (cx<=10) world.setChunkForced(cx,14,true);
                if (cx<=11 || cx==14 || cx==15) world.setChunkForced(cx,15,true);
                if (cx<=13) { world.setChunkForced(cx,17,true); world.setChunkForced(cx,18,true); }
                if (cx<=15) { world.setChunkForced(cx,19,true); world.setChunkForced(cx,20,true); }
                if (cx>=8) world.setChunkForced(cx,8,true);
            }
            if (Files.exists(Path.of("custom.hex")))
                for (int cx=4;cx<=6;cx++) for (int cz=8;cz<=10;cz++) world.setChunkForced(cx,cz,true);
        }
        if (time==-270 && ROM) {
            var names = new ArrayList<>(List.of("rom_product","rom_xor","rom_remap"));
            if (Files.exists(Path.of("custom.hex"))) names.add("custom");
            for (String id : names) {
                Build build = new Build(id);
                build.load(world,new BlockPos(68+56*builds.size(),64,68));
                builds.add(build);
            }
        } else if (time==-40 && ALU) {
            var names = new ArrayList<>(ALUS);
            if (IMPORTS) names.addAll(IMPORTED);
            if (Files.exists(Path.of("custom.hex"))) names.add("custom");
            for (String id : names) {
                Build build = new Build(id);
                build.load(world,new BlockPos(aluX(builds.size()),64,67));
                builds.add(build);
            }
        } else if (time==-40 && CCA) {
            for (String id : List.of("cca2","tiled2_full_adder","cca4","tiled4_full_adder","cca1","cca3")) {
                Build build = new Build(id);
                build.load(world,new BlockPos(68+builds.size()*32,64,66));
                builds.add(build);
            }
        } else if (time==-40 && record) {
            try {
                for (String line : Files.readAllLines(Path.of("probes.txt"))) {
                    String[] fields = line.split(" ");
                    Build build = new Build(fields[0]);
                    build.trace = new StringBuilder();
                    build.tracePads = Integer.parseInt(fields[1]);
                    build.load(world, new BlockPos(66+builds.size()*16,64,66));
                    builds.add(build);
                }
            } catch (IOException e) { throw new IllegalStateException(e); }
            if (builds.isEmpty()) throw new AssertionError("Missing 3D fixtures");
        } else if (time==-40 && !ROM) {
            builds.add(reference(world,new BlockPos(65,64,65)));
            for (String id : List.of("old_sat_add","sat_add","old_adder","adder")) {
                Build build=new Build(id);
                build.load(world,new BlockPos(64+builds.size()*16,64,64));
                builds.add(build);
            }
            builds.add(referenceAdder(world,new BlockPos(144,64,64)));
            for (String id : List.of("v2_adder","v3_adder","split_add","wired_adder")) {
                Build build=new Build(id);
                build.load(world,new BlockPos(64+builds.size()*16,64,64));
                builds.add(build);
            }
            int x = 64;
            for (String id : List.of("v2_sat_add", "v1_split_add", "old_min", "min", "old_max", "max",
                                     "old_abs", "abs", "old_carry", "carry", "sort", "overflow")) {
                Build build=new Build(id);
                build.load(world,new BlockPos(x,64,96));
                builds.add(build);
                x += 16;
            }
            x = 128;
            for (String id : List.of("v4_adder", "compact_adder", "subtractor", "compact_subtractor",
                                     "shallow_subtractor", "v1_abs", "v1_sort")) {
                Build build=new Build(id);
                build.load(world,new BlockPos(x,64,128));
                builds.add(build);
                x += 16;
            }
            if (Files.exists(Path.of("custom.hex"))) {
                Build custom = new Build("custom");
                custom.load(world,new BlockPos(64,64,128));
                builds.add(custom);
            }
            // Keep each comparison at its benchmark coordinates across runs.
            int[][] extraPos = {
                {64,160}, {96,160}, {128,160}, {144,160}, {160,160}, {176,160}, {192,160},
                {68,196}, {88,196}, {108,196}, {128,196}, {148,196}, {168,196}, {188,196}, {212,196},
                {68,244}, {84,244}, {100,244}, {116,244}, {132,244}, {148,244}, {164,244}, {180,244},
                {68,276}, {92,276}, {116,276}, {140,276}, {164,276},
                {68,308}, {88,308}, {108,308}, {128,308}, {152,308}, {176,308}, {200,308}, {224,308},
                {68,180}, {88,180}, {108,180}, {128,180}, {148,180}, {168,180},
                {190,180}, {214,180}, {238,180}, {184,276}, {208,276}, {208,160}, {224,160},
                {68,225}, {88,225}, {108,225}, {128,225}, {148,225}, {168,225},
                {68,296}, {88,296}, {108,296}, {128,296}, {148,296}, {174,296}, {194,292}, {240,244}, {258,163},
                {275,100}, {291,100}
            };
            String[] extraIds = {
                "full_adder", "full_subtractor", "full_carry", "full_borrow",
                "fast_adder", "v1_min", "fast_carry",
                "wire_sat_add", "wire_split_add", "wire_sort", "wire_min", "wire_carry",
                "v1_shallow_subtractor", "v1_full_subtractor", "v1_wire_carry",
                "stack_max", "stack_abs", "wire_abs", "wire_full_borrow", "wire_full_carry", "spatial_adder", "wire_subtractor", "v2_wire_carry",
                "stack_full_adder", "wire_full_adder", "flow_full_adder",
                "stack_full_subtractor", "wire_full_subtractor",
                "tile_carry", "tile_half_adder", "tile_full_adder", "tile_full_subtractor",
                "tiled2_carry", "tiled2_abs", "tiled2_full_adder", "tiled2_full_subtractor",
                "auto_wire_min", "auto_wire_sort", "auto_wire_carry", "auto_wire_sat_add", "auto_sat_add", "auto_full_carry",
                "low_adder", "low_full_adder", "low_stack_full_adder", "low_stack_full_subtractor", "low_carry",
                "v1_fast_adder", "v1_low_carry",
                "select_mux", "select_abs", "select_min", "select_sat", "select_wrap", "select_sat_free",
                "equal", "unequal", "within_two", "in_range", "abs_equal",
                "route_difference", "route_branch", "route_flag", "tiled2_route_difference",
                "standing_range", "survival_range"
            };
            for (int idx = 0; idx < extraIds.length; idx++) {
                Build build = new Build(extraIds[idx]);
                build.load(world, new BlockPos(extraPos[idx][0], 64, extraPos[idx][1]));
                builds.add(build);
            }
        }
        if (time>=0) {
            int row=time/WINDOW, elapsed=time%WINDOW;
            int value2=CCA ? 0 : order.get(row), x2=value2/16, y2=value2%16;
            int value3=ALU || CCA ? value2 : order3.get(row), c3=value3/256, x3=(value3%256)/16, y3=value3%16;
            for (int i=0; i<builds.size(); i++) {
                Build build=builds.get(row%2==0?i:builds.size()-1-i);
                if (CCA) {
                    words.get(row).trial(world,build,elapsed);
                    continue;
                }
                int x = build.threeInput ? x3 : x2;
                int y = build.threeInput ? y3 : y2;
                int cin = build.threeInput ? c3 : 0;
                if (elapsed==0) {
                    if (!record) build.beginTrial(world);
                    if (build.name.startsWith("tiled2_")) {
                        build.drive(world,List.of(build.a.get(0)),x);
                        build.drive(world,List.of(build.b.get(0)),y);
                        build.drive(world,List.of(build.a.get(1)),build.slice1A(x,y,row));
                        build.drive(world,List.of(build.b.get(1)),build.slice1B(x,y,row));
                    } else {
                        build.drive(world,build.a,x);
                        build.drive(world,build.b,y);
                    }
                    if (!build.c.isEmpty()) build.drive(world,build.c,(cin & 1)*15);
                    if (ALU) build.drive(world,build.d,(cin >> 1)*15);
                }
                build.sample(world,x,y,cin,row,elapsed);
            }
        }
        if (++time==WINDOW*trials()) {
            if (record) {
                try {
                    for (Build b:builds) Files.writeString(Path.of(b.name + ".trace"), b.trace);
                    Files.writeString(Path.of("recorded.txt"), "Recorded " + trials() + " trials per 3D build.");
                } catch (IOException e) { throw new IllegalStateException(e); }
                server.halt(false);
                return;
            }
            int errors=0;
            for (Build b:builds) {
                System.out.printf(Locale.ROOT,"HEXWIRE %s failures=%d/%d worst=%d mean=%.3f game ticks glitch_trials=%d extra_changes=%d%n",
                        b.name,b.failures,trials(),b.worst,(double)b.total/trials(),b.glitchTrials,b.extraChanges);
                errors+=b.failures;
            }
            if (errors==0 && CCA) {
                compare("tiled2_full_adder","cca2");
                compare("tiled4_full_adder","cca4");
            }
            if (errors==0 && ALU) {
                compare("alu_small","alu_low");
                compare("alu_arith","alu_arith_low");
                compare("alu_mix","alu_mix_opt");
                compare("alu_mix","alu_mix_low");
                compare("alu_mix_opt","alu_mix_low");
                if (IMPORTS) {
                    compare("import_original","import_fast");
                    compare("import_original","import_low");
                }
            } else if (errors==0 && !CCA && !ROM) {
                compare("standing_range","survival_range");
                compare("select_sat","select_sat_free");
                for (String id : List.of("wire_min","wire_sort","wire_carry","wire_sat_add","sat_add","full_carry"))
                    compare(id,"auto_"+id);
                for (String name : List.of("reference","old_sat_add","v2_sat_add")) compare(name,"sat_add");
                for (String name : List.of("old_adder","reference_adder","v2_adder","v3_adder",
                                           "v4_adder","wired_adder","compact_adder")) compare(name,"adder");
                compare("v4_adder","wired_adder");
                compare("subtractor","compact_subtractor");
                compare("subtractor","shallow_subtractor");
                compare("compact_subtractor","shallow_subtractor");
                compare("v1_shallow_subtractor","shallow_subtractor");
                compare("full_adder","stack_full_adder");
                compare("adder","low_adder");
                compare("carry","low_carry");
                compare("v1_low_carry","low_carry");
                compare("v1_fast_adder","fast_adder");
                compare("full_adder","low_full_adder");
                compare("stack_full_adder","low_stack_full_adder");
                compare("stack_full_subtractor","low_stack_full_subtractor");
                compare("full_adder","wire_full_adder");
                compare("full_adder","flow_full_adder");
                compare("wire_full_adder","flow_full_adder");
                compare("v1_full_subtractor","full_subtractor");
                compare("full_subtractor","stack_full_subtractor");
                compare("full_subtractor","wire_full_subtractor");
                compare("v1_wire_carry","wire_carry");
                compare("v2_wire_carry","wire_carry");
                compare("max","stack_max");
                compare("abs","stack_abs");
                compare("abs","wire_abs");
                compare("full_borrow","wire_full_borrow");
                compare("full_carry","wire_full_carry");
                compare("adder","spatial_adder");
                compare("compact_subtractor","wire_subtractor");
                compare("v1_abs","abs");
                compare("v1_sort","sort");
                compare("v1_split_add","split_add");
                for (String name : List.of("min","max","abs","carry")) compare("old_"+name,name);
                compare("old_min","sort","old_max");
                compare("min","sort","max");
                compare("adder", "fast_adder");
                compare("reference_adder", "fast_adder");
                compare("v1_min", "min");
                compare("v1_min", "wire_min");
                compare("carry", "fast_carry");
                for (String id : List.of("sat_add","split_add","sort","min","carry"))
                    compare(id,"wire_"+id);
            }
            if (errors==0) {
                try {Files.writeString(Path.of("verified.txt"),"Verified " + trials() + " trials per build.");}
                catch (Exception e) {throw new RuntimeException(e);}
            }
            server.halt(false);
        }
    }
}
