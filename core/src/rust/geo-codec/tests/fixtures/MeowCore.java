package io.github.madeye.meow.core;

import java.io.*;
import java.lang.reflect.Field;
import java.nio.file.*;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HexFormat;

/** Host-only JVM fixture for the exact production JNI descriptor, synthetic local files. */
public final class MeowCore {
    private native int nativeDecodeGeoSeed(int inputFd, int outputFd, long offset,
            long encodedBytes, String encodedSha, long rawBytes, String rawSha);

    private static int fd(FileDescriptor descriptor) throws Exception {
        Field field = FileDescriptor.class.getDeclaredField("fd");
        field.setAccessible(true); // host JVM fixture only, never Android reflection
        return field.getInt(descriptor);
    }
    public static String sha(byte[] data) throws Exception {
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(data));
    }
    public static byte[] encode(String helper, byte[] raw) throws Exception {
        Process p = new ProcessBuilder(helper, "encode").redirectError(ProcessBuilder.Redirect.DISCARD).start();
        try (OutputStream out = p.getOutputStream()) { out.write(raw); }
        byte[] result;
        try (InputStream in = p.getInputStream()) { result = in.readAllBytes(); }
        if (p.waitFor() != 0) throw new IOException("encode fixture");
        return result;
    }

    /** Actual same JNI function, operating on a synthetic stored span and existing pending output. */
    public static void decodeFixture(File source, FileOutputStream output, long offset,
            long encodedBytes, String encodedSha, long rawBytes, String rawSha) throws Exception {
        try (RandomAccessFile in = new RandomAccessFile(source, "r")) {
            in.seek(1);
            int rc = new MeowCore().nativeDecodeGeoSeed(fd(in.getFD()), fd(output.getFD()), offset,
                    encodedBytes, encodedSha, rawBytes, rawSha);
            assert in.getFilePointer() == 1; // pread does not modify borrowed APK position
            if (rc != 0) throw new IOException("geo:seed:decode");
        }
    }

    private static void test(String helper, Path dir) throws Exception {
        byte[] raw = "synthetic geodata".repeat(1024).getBytes(java.nio.charset.StandardCharsets.UTF_8);
        byte[] zip = encode(helper, raw);
        byte[] prefix = new byte[37], suffix = new byte[33];
        Arrays.fill(prefix, (byte) 0x45);
        Arrays.fill(suffix, (byte) 0x99);
        Path input = dir.resolve("span.fixture");
        ByteArrayOutputStream stream = new ByteArrayOutputStream();
        stream.write(prefix); stream.write(zip); stream.write(suffix);
        Files.write(input, stream.toByteArray());
        String encodedHash = sha(zip), rawHash = sha(raw);
        Path output = dir.resolve("pending.fixture");
        try (FileOutputStream out = new FileOutputStream(output.toFile())) {
            decodeFixture(input.toFile(), out, prefix.length, zip.length, encodedHash, raw.length, rawHash);
            assert out.getChannel().position() == raw.length;
            out.getFD().sync();
        }
        assert Arrays.equals(Files.readAllBytes(output), raw);
        // Invalid offset/length/hash, late raw SHA failure, source/target mismatch.
        try (RandomAccessFile in = new RandomAccessFile(input.toFile(), "r")) {
            in.seek(1);
            int inputFd = fd(in.getFD());
            MeowCore core = new MeowCore();
            for (int i=0;i<7;i++) {
                try (FileOutputStream out = new FileOutputStream(output.toFile())) {
                    int outFd=fd(out.getFD());
                    int rc=switch(i) {
                        case 0 -> core.nativeDecodeGeoSeed(-1,outFd,prefix.length,zip.length,encodedHash,raw.length,rawHash);
                        case 1 -> core.nativeDecodeGeoSeed(inputFd,-1,prefix.length,zip.length,encodedHash,raw.length,rawHash);
                        case 2 -> core.nativeDecodeGeoSeed(inputFd,outFd,-1,zip.length,encodedHash,raw.length,rawHash);
                        case 3 -> core.nativeDecodeGeoSeed(inputFd,outFd,prefix.length,zip.length+suffix.length+1,
                                encodedHash,raw.length,rawHash);
                        case 4 -> core.nativeDecodeGeoSeed(inputFd,outFd,prefix.length,zip.length-1,encodedHash,raw.length,rawHash);
                        case 5 -> core.nativeDecodeGeoSeed(inputFd,outFd,prefix.length,zip.length,encodedHash,raw.length,"1".repeat(64));
                        default -> core.nativeDecodeGeoSeed(inputFd,outFd,prefix.length,zip.length+1,encodedHash,raw.length,rawHash);
                    };
                    assert rc != 0;
                    assert in.getFilePointer() == 1;
                    assert Files.size(output) <= raw.length;
                    if(i==5) assert Files.size(output)==raw.length; // late failure real
                }
            }
            byte[] existing = "existing database".getBytes(java.nio.charset.StandardCharsets.UTF_8);
            Files.write(output,existing);
            try (RandomAccessFile out = new RandomAccessFile(output.toFile(),"rw")) {
                assert core.nativeDecodeGeoSeed(inputFd,fd(out.getFD()),prefix.length,zip.length,encodedHash,
                        raw.length,rawHash)!=0;
                assert out.getFilePointer()==0;
            }
            assert Arrays.equals(Files.readAllBytes(output),existing);
        }
    }
    public static void main(String[] args) throws Exception {
        System.load(args[0]);
        Path root=Files.createTempDirectory("geo-jni-fixture-");
        try { test(args[1],root); }
        finally {
            try(var entries=Files.list(root)){for(Path p: entries.toList())Files.deleteIfExists(p);}
            Files.delete(root);
        }
        System.out.println("Geo JNI exact FD span, hashes, failure and ownership checks passed");
    }
}
