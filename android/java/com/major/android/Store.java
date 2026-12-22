package com.major.android;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** The associated PC and the video choices. The token is readable only through this phone's keystore. */
final class Store {
    static final int[] SIZES = {720, 960, 1280, 1600, 1920};
    static final int[] BITRATES = {2, 4, 8, 12, 20};
    static final int[] RATES = {15, 30, 60};

    private static final String KEY = "major-token";
    private final SharedPreferences saved;

    Store(Context context) { saved = context.getSharedPreferences("major", Context.MODE_PRIVATE); }

    boolean paired() { return saved.contains("token"); }
    String host() { return saved.getString("host", ""); }
    int port() { return saved.getInt("port", 49977); }
    String pin() { return saved.getString("pin", ""); }
    String pcName() { return saved.getString("name", "PC"); }

    int choice(String name, int fallback) { return saved.getInt(name, fallback); }
    void choose(String name, int value) { saved.edit().putInt(name, value).apply(); }
    int maxSide() { return pick(SIZES, choice("size", 2)); }
    int bitrate() { return pick(BITRATES, choice("bitrate", 1)) * 1_000_000; }
    int fps() { return pick(RATES, choice("fps", 1)); }

    private static int pick(int[] list, int index) { return list[Math.max(0, Math.min(index, list.length - 1))]; }

    void pair(String host, int port, String pin, String token, String name) throws GeneralSecurityException {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key());
        byte[] secret = cipher.doFinal(token.getBytes(StandardCharsets.UTF_8));
        saved.edit().putString("host", host).putInt("port", port).putString("pin", pin).putString("name", name.isEmpty() ? "PC" : name)
            .putString("iv", Base64.encodeToString(cipher.getIV(), Base64.NO_WRAP))
            .putString("token", Base64.encodeToString(secret, Base64.NO_WRAP)).apply();
    }

    String token() throws GeneralSecurityException {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        byte[] iv = Base64.decode(saved.getString("iv", ""), Base64.NO_WRAP);
        cipher.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, iv));
        return new String(cipher.doFinal(Base64.decode(saved.getString("token", ""), Base64.NO_WRAP)), StandardCharsets.UTF_8);
    }

    /** The address stays, to make the next association quicker. */
    void forget() { saved.edit().remove("token").remove("iv").remove("pin").remove("name").apply(); }

    private static SecretKey key() throws GeneralSecurityException {
        try {
            KeyStore store = KeyStore.getInstance("AndroidKeyStore");
            store.load(null);
            SecretKey key = (SecretKey) store.getKey(KEY, null);
            if (key != null) return key;
            KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            generator.init(new KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
            return generator.generateKey();
        } catch (java.io.IOException error) {
            throw new GeneralSecurityException(error);
        }
    }
}
