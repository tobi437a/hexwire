import java.nio.file.*;
import java.util.*;
import java.io.IOException;

import net.minecraft.core.BlockPos;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.nbt.*;

// Read the exported single-region schematic independently, then let the
// vanilla template manager handle data fixing, placement and updates.
class WordProbe {
    static ListTag xyz(int x, int y, int z) {
        ListTag v = new ListTag();
        for (int n : new int[]{x,y,z}) v.add(IntTag.valueOf(n));
        return v;
    }

    static int coord(CompoundTag t, String key) {
        return t.getInt(key).orElseThrow();
    }

    static int width, length;
    static void prepare(String name) throws IOException {
        var root = NbtIo.readCompressed(Path.of(name + ".litematic"), NbtAccounter.create(64000000));
        var region = root.getCompoundOrEmpty("Regions").getCompoundOrEmpty("Circuit");
        var size = region.getCompoundOrEmpty("Size");
        width = coord(size,"x");
        int height = coord(size,"y");
        length = coord(size,"z");
        var data = new CompoundTag();
        data.putInt("DataVersion",coord(root,"MinecraftDataVersion"));
        data.put("size",xyz(width,height,length));
        var palette = region.getListOrEmpty("BlockStatePalette");
        data.put("palette",palette);
        var packed = region.getLongArray("BlockStates").orElseThrow();
        var barrels = new HashMap<Integer,CompoundTag>();
        for (var tag : region.getListOrEmpty("TileEntities")) {
            var t = (CompoundTag)tag;
            barrels.put((coord(t,"y")*length + coord(t,"z"))*width + coord(t,"x"),t);
        }
        var blocks = new ListTag();
        int bits = Math.max(2,32-Integer.numberOfLeadingZeros(palette.size()-1));
        for (int i=0; i<width*length*height; i++) {
            int state=0;
            for (int k=0;k<bits;k++) {
                int bit=i*bits+k;
                state |= ((packed[bit/64] >>> (bit%64)) & 1) << k;
            }
            if (state==0) continue;
            var block = new CompoundTag();
            block.put("pos",xyz(i%width,i/width/length,i/width%length));
            block.putInt("state",state);
            if (barrels.containsKey(i)) block.put("nbt",barrels.remove(i));
            blocks.add(block);
        }
        if (!barrels.isEmpty() || blocks.size()!=coord(root.getCompoundOrEmpty("Metadata"),"TotalBlocks"))
            throw new AssertionError("Inconsistent schematic");
        data.put("blocks",blocks);
        data.put("entities",new ListTag());
        NbtIo.writeCompressed(data,Path.of("world/datapacks/hexwire/data/hexwire/structure/" + name + ".nbt"));
    }

    final Probe.Build build = new Probe.Build("product");
    final List<Integer> pairs = new ArrayList<>(List.of(
        0xffff,0x0000,0x010f,0x1010,0x0ff0,0x7f81,0xfeff,0x8002,
        0x80ff,0xff80,0x55aa,0xaaaa,0xf00f,0x0f0f,0x1234,0xff00));
    static final int WINDOW = 1600;
    int tick = -WINDOW-100;
    WordProbe(boolean stress) {
        if (stress) new Random(444).ints(48,0,65536).forEach(pairs::add);
    }

    void tick(GameTestServer server) {
        var world=server.overworld();
        if (tick==-WINDOW-100) {
            for (int x=4;x<=(67+width)/16;x++)
                for (int z=4;z<=(67+length)/16;z++) world.setChunkForced(x,z,true);
        }
        if (tick==-WINDOW) {
            build.load(world,new BlockPos(68,64,68));
            if (build.a.size()!=2 || build.b.size()!=2 || !build.wireDriven)
                throw new AssertionError("Missing word ports");
            // Scan order is north to south, most significant digit first.
        }
        if (tick>=0) {
            int row=tick/WINDOW, elapsed=tick%WINDOW;
            int pair=pairs.get(row), a=pair/256, b=pair%256;
            if (elapsed==0) {
                for (int i=0;i<2;i++) {
                    int shift=4*(1-i);
                    build.drive(world,List.of(build.a.get(i)),(a>>shift)&15);
                    build.drive(world,List.of(build.b.get(i)),(b>>shift)&15);
                }
                build.lastWrong=-1;
            }
            int value=0;
            for (int i=0;i<4;i++) value |= build.read(world,i) << (4*i);
            if (value!=a*b) build.lastWrong=elapsed;
            if (elapsed==WINDOW-1) {
                if (value!=a*b) {
                    build.failures++;
                    System.out.printf("HEXWIRE %d * %d got %d expected %d%n",a,b,value,a*b);
                }
                int delay=Math.max(0,build.lastWrong+1-2);
                build.worst=Math.max(build.worst,delay);
                build.total+=delay;
            }
        }
        if (++tick==WINDOW*pairs.size()) {
            System.out.printf(Locale.ROOT,"HEXWIRE product failures=%d/%d worst=%d mean=%.3f game ticks%n",
                    build.failures,pairs.size(),build.worst,(double)build.total/pairs.size());
            if (build.failures==0) {
                try { Files.writeString(Path.of("verified.txt"),"Verified "+pairs.size()+" 8-bit products."); }
                catch (IOException e) { throw new IllegalStateException(e); }
            }
            server.halt(false);
        }
    }
}
