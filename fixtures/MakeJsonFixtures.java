// Generates EXIficient-for-JSON reference fixtures in fixtures/exificient/json.
//
// Run from the repository root (Java 11 or later; no compile step):
//
//     sh fixtures/fetch-exificient-json.sh    # once: downloads jars to fixtures/jars
//     java -cp 'fixtures/jars/*' fixtures/MakeJsonFixtures.java
//
import com.siemens.ct.exi.core.CodingMode;
import com.siemens.ct.exi.core.EXIFactory;
import com.siemens.ct.exi.core.EncodingOptions;
import com.siemens.ct.exi.core.helpers.DefaultEXIFactory;
import com.siemens.ct.exi.json.EXIforJSONGenerator;

import java.io.*;
import java.nio.file.*;

public class MakeJsonFixtures {
    public static void main(String[] args) throws Exception {
        Path inDir = Paths.get("fixtures/input/json");
        Path outDir = Paths.get("fixtures/exificient/json");
        Files.createDirectories(outDir);

        String[] names = {
            "example1",
            "glossary",
            "example3",
            "escaping",
            "types",
            "top_array",
            "top_primitive",
        };

        int n = 0;
        for (String name : names) {
            Path src = inDir.resolve(name + ".json");
            if (name.equals("top_primitive")) {
                // javax.json 1.0.4 only parses RFC 4627 root objects/arrays;
                // drive EXIforJSONGenerator directly for a top-level string.
                EXIFactory ef = DefaultEXIFactory.newInstance();
                ef.setCodingMode(CodingMode.BIT_PACKED);
                EXIforJSONGenerator gen = new EXIforJSONGenerator(ef);
                try (OutputStream os = Files.newOutputStream(outDir.resolve(name + ".exi"))) {
                    gen.setOutputStream(os);
                    gen.writeStartDocument();
                    gen.writeString("hello");
                    gen.writeEndDocument();
                }
            } else {
                encode(src, outDir.resolve(name + ".exi"), CodingMode.BIT_PACKED, false);
            }
            n++;
        }

        // Extra byte-aligned and with-options variants
        for (String name : new String[]{"example1", "escaping"}) {
            Path src = inDir.resolve(name + ".json");
            encode(src, outDir.resolve(name + "-byte.exi"), CodingMode.BYTE_PACKED, false);
            encode(src, outDir.resolve(name + "-options.exi"), CodingMode.BIT_PACKED, true);
            n += 2;
        }

        System.out.println(n + " EXI4JSON fixtures written to " + outDir);
    }

    static void encode(Path src, Path dst, CodingMode mode, boolean withOptions) throws Exception {
        EXIFactory ef = DefaultEXIFactory.newInstance();
        ef.setCodingMode(mode);
        if (withOptions) {
            ef.getEncodingOptions().setOption(EncodingOptions.INCLUDE_OPTIONS);
        }
        EXIforJSONGenerator gen = new EXIforJSONGenerator(ef);
        try (InputStream is = Files.newInputStream(src);
             OutputStream os = Files.newOutputStream(dst)) {
            gen.generate(is, os);
        }
    }
}
