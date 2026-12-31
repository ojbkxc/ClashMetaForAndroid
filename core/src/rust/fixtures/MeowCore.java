package io.github.madeye.meow.core;

import static java.nio.charset.StandardCharsets.UTF_8;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.Base64;
import java.util.HexFormat;

// Same class and JVM descriptor as the Android binding. No network or live nodes.
public final class MeowCore {
    private native byte[] nativeProfile(int op, byte[] primary, byte[] request);
    private byte[] call(int op, byte[] input, String request) {
        return nativeProfile(op, input, request.getBytes(UTF_8));
    }
    private void exercise() throws Exception {
        byte[] empty = new byte[0];
        byte[] link = "anytls://fixture%3A%40%2F%23%3F%E5%AF%86@example.invalid:8443?sni=example.invalid#Shared%20node".getBytes(UTF_8);
        byte[] primary = call(1, link, "");
        assert primary != null && !Arrays.equals(link, primary);
        assert call(2, link, "") == null;
        assert Arrays.equals(primary, call(2, Base64.getEncoder().encode(primary), ""));
        // Fetched node-only sources must produce a strictly native primary
        // through the actual primary-only JNI boundary, never a local QR.
        byte[] uriFeed = ("hysteria2://fixture@example.invalid:443?alpn=h3#HY2\n"
            + "anytls://fixture@example.invalid:443#Any").getBytes(UTF_8);
        byte[] singBox = ("{\"outbounds\":[{\"type\":\"http\",\"tag\":\"Http\","
            + "\"server\":\"example.invalid\",\"server_port\":80}]}").getBytes(UTF_8);
        for (byte[] feed : new byte[][]{uriFeed, singBox}) {
            byte[] candidate = call(2, feed, "");
            assert candidate != null && !Arrays.equals(candidate, feed);
            assert Arrays.equals(candidate, call(2, Base64.getEncoder().encode(feed), ""));
            assert Arrays.equals(candidate, call(2, candidate, ""));
            assert call(1, feed, "") == null;
            assert call(1, Base64.getEncoder().encode(feed), "") == null;
            assert !new String(call(3, feed, ""), UTF_8).startsWith("ok:");
            assert new String(call(3, candidate, ""), UTF_8).startsWith("ok:");
            assert call(2, Base64.getEncoder().encode(Base64.getEncoder().encode(feed)), "") == null;
        }
        byte[] invalidFeed = (new String(uriFeed, UTF_8)
            + "\nunsupported://fixture@example.invalid:443#bad").getBytes(UTF_8);
        assert call(2, invalidFeed, "") == null;
        assert call(2, Base64.getEncoder().encode(invalidFeed), "") == null;
        // Actual framed entry rejects malformed row 2 without emitting credentials or labels.
        byte[] badAnyTls = ("hysteria2://fixture@example.invalid:443#first\n"
            + "anytls://synthetic-secret@example.invalid:443?unknown=private#second").getBytes(UTF_8);
        byte[] badSingBox = ("{\"outbounds\":[{\"type\":\"http\",\"server\":\"example.invalid\",\"server_port\":80},"
            + "{\"type\":\"anytls\",\"server\":\"example.invalid\",\"server_port\":443,"
            + "\"password\":\"synthetic-secret\",\"tls\":{\"enabled\":true},\"idle_session_timeout\":\"30.5s\"}]}").getBytes(UTF_8);
        for (byte[] input : new byte[][]{badAnyTls, badSingBox}) {
            for (byte[] wire : new byte[][]{input, Base64.getEncoder().encode(input)}) {
                assert Arrays.equals(new byte[]{2, 0, 2, 2, 3}, call(10, wire, ""));
                assert call(2, wire, "") == null;
                assert Arrays.equals(new byte[]{1, 'f', 'o', 'r', 'm', 'a', 't'}, call(9, wire, ""));
            }
        }
        assert Arrays.equals(new byte[]{2, 0, 3, 0, 1}, call(10, invalidFeed, ""));

        assert call(2, ("{\"route\":{\"final\":\"direct\"},"
            + new String(singBox, UTF_8).substring(1)).getBytes(UTF_8), "") == null;

        StringBuilder large = new StringBuilder("{\"mode\":\"rule\",\"proxies\":[");
        for (int i = 0; i < 500; i++) {
            if (i != 0) large.append(',');
            large.append("{\"name\":\"fixture ").append(i).append(' ').append("x".repeat(96))
                .append("\",\"type\":\"anytls\",\"server\":\"example.invalid\",\"port\":443,\"password\":\"synthetic fixture only\",\"udp\":true}");
        }
        byte[] largePrimary = large.append("],\"rules\":[\"MATCH,REJECT\"]}").toString().getBytes(UTF_8);
        byte[] largeEnvelope = Base64.getEncoder().encode(largePrimary);
        assert largeEnvelope.length > 65_536;
        assert Arrays.equals(largePrimary, call(2, largeEnvelope, ""));
        assert Arrays.equals(largePrimary, call(1, largeEnvelope, ""));
        assert new String(call(3, largePrimary, ""), UTF_8).startsWith("ok:");
        assert call(3, largeEnvelope, "") != null && !new String(call(3, largeEnvelope, ""), UTF_8).startsWith("ok:");
        assert !new String(call(3, link, ""), UTF_8).startsWith("ok:");
        assert new String(call(3, primary, ""), UTF_8).startsWith("ok:");
        assert new String(call(4, primary, ""), UTF_8).equals("[\"Shared node\"]");
        String digest = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(primary));
        String args = "[\"PROXY\",\"Shared node\",\"" + digest + "\"";
        String row = new String(call(5, primary, args + "]"), UTF_8);
        assert row.matches("[0-9a-f]{64}");
        assert Arrays.equals(link, call(6, primary, args + ",\"" + row + "\"]"));
        assert call(6, primary, args + ",\"stale\"]") == null;
        assert call(5, primary, args + ",\"" + row + "\"]") == null;
        assert !new String(call(7, primary, "{}"), UTF_8).contains("fixture");
        String meta = new String(call(8, empty, "[[\"upload=1;unknown=private;total=120\"],[\"6\"]]"), UTF_8);
        assert meta.equals("[\"upload=1;total=120\",\"6\"]");
        // Same primary-only result for old and new import operations.
        for (int op : new int[]{9, 10}) {
            byte[] framed = call(op, largeEnvelope, "");
            assert framed[0] == 0;
            assert Arrays.equals(largePrimary, Arrays.copyOfRange(framed, 1, framed.length));
            String dns = "{\"enable\":true,\"enhanced-mode\":\"fake-ip\","
                + "\"fake-ip-range\":\"28.0.0.0/8\",\"ipv6\":false,\"fake-ip-filter\":[],"
                + "\"nameserver\":[\"https://secret@private.invalid/fixture\"],"
                + "\"default-nameserver\":[\"192.0.2.53\"],\"proxy-server-nameserver\":[\"203.0.113.53\"]}";
            byte[] denied = ("{\"mode\":\"rule\",\"rules\":[\"MATCH,REJECT\"],"
                + "\"proxies\":[{\"name\":\"test\",\"type\":\"anytls\",\"server\":\"example.invalid\","
                + "\"port\":443,\"password\":\"fixture\"}],\"dns\":" + dns + "}").getBytes(UTF_8);
            byte[] refused = call(op, denied, "");
            assert refused[0] == 1 && new String(refused, 1, refused.length - 1, UTF_8).equals("dns_nameserver");
            assert new String(call(3, denied, ""), UTF_8).equals("dns_nameserver");
            assert call(op - 8, denied, "") == null;
            byte[] unknown = call(op, "bad profile".getBytes(UTF_8), "");
            assert unknown[0] == 1 && new String(unknown, 1, unknown.length - 1, UTF_8).equals("format");
            assert call(op, denied, "extra") == null;
        }
        assert call(0, primary, "") == null;
        assert call(4, new byte[(8 << 20) + 1], "") == null;
        assert nativeProfile(7, primary, new byte[384 * 1024 + 1]) == null;
        assert call(3, primary, "extra") == null;
        System.out.println("Rust JNI profile checks passed");
    }
    public static void main(String[] args) throws Exception {
        System.load(args[0]);
        new MeowCore().exercise();
    }
}
