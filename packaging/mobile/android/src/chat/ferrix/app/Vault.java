package chat.ferrix.app;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.biometrics.BiometricManager;
import android.hardware.biometrics.BiometricPrompt;
import android.os.Build;
import android.os.CancellationSignal;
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

/** Keys that never leave the key store of Android, and what is sealed with them. */
final class Vault {
    private static final String STORE = "AndroidKeyStore";
    private static final String DEVICE = "ferrix-device";
    /** Works only right after a finger or a face was recognized. */
    private static final String PERSON = "ferrix-person";
    private static final int IV = 12;

    private Vault() {}

    private static SecretKey key(String name, boolean make) throws Exception {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        SecretKey found = (SecretKey) store.getKey(name, null);
        if (found != null || !make) return found;
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        KeyGenParameterSpec.Builder spec =
                new KeyGenParameterSpec.Builder(name, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setKeySize(256)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE);
        if (name.equals(PERSON)) {
            // A new finger on the device makes it worthless.
            spec.setUserAuthenticationRequired(true).setInvalidatedByBiometricEnrollment(true);
        }
        generator.init(spec.build());
        return generator.generateKey();
    }

    private static String sealed(Cipher cipher, byte[] data) throws GeneralSecurityException {
        byte[] hidden = cipher.doFinal(data);
        byte[] out = new byte[IV + hidden.length];
        System.arraycopy(cipher.getIV(), 0, out, 0, IV);
        System.arraycopy(hidden, 0, out, IV, hidden.length);
        return Base64.encodeToString(out, Base64.NO_WRAP);
    }

    static String seal(String data) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key(DEVICE, true));
        return sealed(cipher, Base64.decode(data, Base64.NO_WRAP));
    }

    static String open(String data) throws Exception {
        byte[] bytes = Base64.decode(data, Base64.NO_WRAP);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key(DEVICE, false), new GCMParameterSpec(128, bytes, 0, IV));
        return Base64.encodeToString(cipher.doFinal(bytes, IV, bytes.length - IV), Base64.NO_WRAP);
    }

    // --- opening with a finger or a face ---

    private static SharedPreferences kept(Context context) {
        return context.getSharedPreferences("person", Context.MODE_PRIVATE);
    }

    /** `on`, `off`, or `no` if this device cannot do it. */
    static String state(Context context) {
        BiometricManager manager = context.getSystemService(BiometricManager.class);
        int can =
                manager == null
                        ? BiometricManager.BIOMETRIC_ERROR_NO_HARDWARE
                        : Build.VERSION.SDK_INT >= 30
                                ? manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                                : manager.canAuthenticate();
        if (can != BiometricManager.BIOMETRIC_SUCCESS) return "no";
        return kept(context).contains("passphrase") ? "on" : "off";
    }

    static void forget(Context context) throws Exception {
        kept(context).edit().clear().commit();
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        store.deleteEntry(PERSON);
    }

    private interface Done {
        void with(Cipher cipher) throws GeneralSecurityException;
    }

    private static void prompt(Activity activity, Cipher cipher, Done done) {
        BiometricPrompt prompt =
                new BiometricPrompt.Builder(activity)
                        .setTitle(activity.getString(R.string.person_title))
                        .setNegativeButton(
                                activity.getString(R.string.person_passphrase),
                                activity.getMainExecutor(),
                                (dialog, which) -> changed())
                        .build();
        prompt.authenticate(
                new BiometricPrompt.CryptoObject(cipher),
                new CancellationSignal(),
                activity.getMainExecutor(),
                new BiometricPrompt.AuthenticationCallback() {
                    @Override
                    public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult result) {
                        try {
                            done.with(result.getCryptoObject().getCipher());
                        } catch (GeneralSecurityException e) {
                            Ferrix.log("the key does not work", e);
                        }
                        changed();
                    }

                    @Override
                    public void onAuthenticationError(int code, CharSequence text) {
                        changed();
                    }
                });
    }

    private static void changed() {
        Ferrix.tell(Ferrix.json("what", "device"));
    }

    /** Keeps the passphrase for the next time. */
    static void remember(Activity activity, String passphrase) throws Exception {
        if (activity == null) return;
        forget(activity);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key(PERSON, true));
        activity.runOnUiThread(
                () ->
                        prompt(activity, cipher, ready -> {
                            String hidden = sealed(ready, passphrase.getBytes(StandardCharsets.UTF_8));
                            kept(activity).edit().putString("passphrase", hidden).apply();
                        }));
    }

    static void unlock(Activity activity) throws Exception {
        String hidden = activity == null ? null : kept(activity).getString("passphrase", null);
        if (hidden == null) return;
        byte[] bytes = Base64.decode(hidden, Base64.NO_WRAP);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        try {
            cipher.init(Cipher.DECRYPT_MODE, key(PERSON, false), new GCMParameterSpec(128, bytes, 0, IV));
        } catch (GeneralSecurityException e) {
            // Another finger was added to the device: the passphrase has to do it again.
            forget(activity);
            changed();
            return;
        }
        activity.runOnUiThread(
                () ->
                        prompt(activity, cipher, ready -> {
                            String text = new String(ready.doFinal(bytes, IV, bytes.length - IV), StandardCharsets.UTF_8);
                            Ferrix.tell(Ferrix.json("do", "unlock", "passphrase", text));
                        }));
    }
}
