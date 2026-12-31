package io.github.madeye.meow.core;

import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.security.SecureRandom;
import java.util.HexFormat;

/** Actual pinned host JNI, isolated loopback only, no VPN or TUN. */
public final class MeowCore {
    private native void nativeInit();
    private native void nativeSetHomeDir(String dir);
    private native void nativeSetSystemDns(String[] servers);
    private native int nativeValidateConfig(String yaml);
    private native int nativeStartEngine(String addr, String secret, String mode, boolean builtinDns,
        boolean ipv6, boolean captivePortalBypass, String[] captivePortalRules);
    private native boolean nativeIsRunning();
    private native String nativeApiSecret();
    private native boolean nativeTunIpv6();
    private native void nativeStopEngine();

    private static final InetAddress V4 = ipv4();
    private static InetAddress ipv4() {
        try { return InetAddress.getByAddress(new byte[]{127, 0, 0, 1}); }
        catch (UnknownHostException impossible) { throw new AssertionError(impossible); }
    }
    private static void check(boolean ok, String stage) {
        if (!ok) throw new AssertionError(stage);
    }
    private static String secret() {
        byte[] b = new byte[32];
        new SecureRandom().nextBytes(b);
        return HexFormat.of().formatHex(b);
    }
    private static int port() throws IOException {
        try (ServerSocket s = new ServerSocket(0, 1, V4)) { return s.getLocalPort(); }
    }
    private static int status(int port, String token) throws IOException {
        try (Socket s = new Socket(Proxy.NO_PROXY)) {
            s.connect(new InetSocketAddress(V4, port), 2000);
            s.setSoTimeout(2000);
            String auth = token == null ? "" : "Authorization: Bearer " + token + "\r\n";
            s.getOutputStream().write(("GET /version HTTP/1.1\r\nHost: 127.0.0.1:" + port + "\r\n" +
                auth + "Connection: close\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
            ByteArrayOutputStream line = new ByteArrayOutputStream();
            int b;
            while (line.size() < 128 && (b = s.getInputStream().read()) >= 0 && b != '\n') line.write(b);
            String[] fields = line.toString(StandardCharsets.US_ASCII).split(" ");
            check(fields.length >= 2 && fields[0].startsWith("HTTP/"), "controller status framing");
            return Integer.parseInt(fields[1]);
        }
    }
    private static void retired(int old) throws IOException, InterruptedException {
        long start = System.nanoTime();
        while (System.nanoTime() - start < 4_000_000_000L) {
            try (Socket s = new Socket(Proxy.NO_PROXY)) { s.connect(new InetSocketAddress(V4, old), 200); }
            catch (ConnectException refused) { return; }
            Thread.sleep(50);
        }
        throw new AssertionError("old controller still accepting connections");
    }
    private int start(int p, String secret, boolean v6) {
        return nativeStartEngine("127.0.0.1:" + p, secret, "rule", false, v6, false, new String[0]);
    }
    private void stopped() {
        check(!nativeIsRunning(), "stopped engine");
        check("".equals(nativeApiSecret()), "retired secret");
        check(!nativeTunIpv6(), "stopped IPv6");
    }
    private void exercise(Path home) throws Exception {
        nativeInit();
        System.out.println("PINNED_JNI_PHASE:INIT");
        nativeSetHomeDir(home.toString());
        System.out.println("PINNED_JNI_PHASE:HOME_SET");
        nativeSetSystemDns(new String[0]);
        System.out.println("PINNED_JNI_PHASE:SYSTEM_DNS");
        stopped();
        Path file = home.resolve("config.yaml");
        check(!Files.exists(file), "fixture starts without primary");
        check(nativeValidateConfig("[") != 0, "malformed YAML rejected");
        stopped();
        int vacant = port();
        check(start(vacant, secret(), false) != 0, "missing config must not fallback");
        stopped();
        retired(vacant);
        check(!Files.exists(file), "failed validation and start do not create primary");
        System.out.println("PINNED_JNI_PHASE:NEGATIVE");
        // Listenerless reject-only route. Unused proxy and DNS use numeric loopback only.
        String config = """
            mode: rule
            proxies:
              - {name: fixture, type: anytls, server: 127.0.0.1, port: 9, password: offline-fixture, sni: fixture.invalid}
            proxy-groups:
              - {name: Routes, type: select, proxies: [fixture]}
            rules: ['MATCH,REJECT']
            dns:
              enable: true
              enhanced-mode: fake-ip
              fake-ip-range: 28.0.0.0/8
              ipv6: false
              nameserver: ['127.0.0.1']
              default-nameserver: ['127.0.0.1']
              proxy-server-nameserver: ['127.0.0.1']
            """;
        check(nativeValidateConfig(config) == 0, "actual JNI validates synthetic config");
        stopped();
        check(!Files.exists(file), "successful validation does not create primary");
        Files.writeString(file, config, StandardOpenOption.CREATE_NEW);
        System.out.println("PINNED_JNI_PHASE:VALIDATE");
        int previous = -1;
        String previousSecret = null;
        try {
            for (boolean ipv6 : new boolean[]{false, true}) {
                int p = port();
                for (int attempt = 0; p == previous && attempt < 8; attempt++) p = port();
                check(p != previous, "distinct restart port");
                String current = secret();
                check(start(p, current, ipv6) == 0, "actual JNI start");
                check(nativeIsRunning() && current.equals(nativeApiSecret()), "engine ownership");
                check(nativeTunIpv6() == ipv6, "native family readback");
                check(status(p, null) == 401 && status(p, current) == 200, "actual loopback auth");
                if (previousSecret != null) check(status(p, previousSecret) == 401, "retired credential rejected");
                check(start(p, secret(), ipv6) != 0 && current.equals(nativeApiSecret()) &&
                    status(p, current) == 200, "duplicate start leaves current owner");
                System.out.println(ipv6 ? "PINNED_JNI_PHASE:SECOND_START" : "PINNED_JNI_PHASE:FIRST_START");
                nativeStopEngine();
                stopped();
                retired(p);
                nativeStopEngine();
                stopped();
                check(Files.readString(file).equals(config), "authored synthetic primary unchanged");
                System.out.println(ipv6 ? "PINNED_JNI_PHASE:SECOND_STOP" : "PINNED_JNI_PHASE:FIRST_STOP");
                previous = p;
                previousSecret = current;
            }
        } finally {
            nativeStopEngine();
            Files.deleteIfExists(file);
        }
        nativeSetHomeDir("");
        System.out.println("PINNED_JNI_LIFECYCLE_OK: validate,start,auth,duplicate,stop,restart; no TUN");
    }
    public static void main(String[] args) throws Exception {
        check(args.length == 2, "arguments");
        System.out.println("PINNED_JNI_PHASE:VM");
        System.load(Path.of(args[0]).toAbsolutePath().toString());
        System.out.println("PINNED_JNI_PHASE:LIBRARY");
        Path home = Path.of(args[1]).toAbsolutePath();
        check(home.getFileName().toString().equals("meow"), "fixture home basename");
        Files.createDirectory(home);
        System.out.println("PINNED_JNI_PHASE:HOME");
        new MeowCore().exercise(home);
    }
}
