package com.photox.photox_mobile;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.Context;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.BatteryManager;
import android.os.Build;
import android.provider.MediaStore;
import android.util.Size;
import android.view.WindowManager;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Hand-compiled platform bridge called from Rust through JNI. */
public final class AndroidHelpers {
    private static final String PREFS = "photox_secure";
    private static final String KEY_ALIAS = "photox_mobile_session_key";
    private static final String SESSION_KEY = "session";

    private AndroidHelpers() {}

    public static String dispatch(
            Context context,
            String request,
            String a1,
            String a2,
            String a3,
            String a4) {
        try {
            switch (request) {
                case "filesDir":
                    return context.getFilesDir().getAbsolutePath();
                case "permissionStatus":
                    return permissionStatus(context);
                case "requestPermissions":
                    requestPermissions(context);
                    return "requested";
                case "folders":
                    return folders(context);
                case "count":
                    return Long.toString(count(context, emptyToNull(a1)));
                case "page":
                    return page(
                            context,
                            emptyToNull(a1),
                            Long.parseLong(a2),
                            Integer.parseInt(a3));
                case "scanNew":
                    return scanNew(context, a1, Long.parseLong(a2));
                case "fileFor":
                    return fileFor(context, a1);
                case "thumbnailFor":
                    return thumbnailFor(context, a1, Integer.parseInt(a2));
                case "playableUri":
                    return playableUri(context, a1);
                case "secureRead":
                    return secureRead(context);
                case "secureWrite":
                    secureWrite(context, a1);
                    return "";
                case "secureClear":
                    secureClear(context);
                    return "";
                case "isUnmetered":
                    return isUnmetered(context) ? "1" : "0";
                case "isCharging":
                    return isCharging(context) ? "1" : "0";
                case "setAwake":
                    setAwake(context, "1".equals(a1));
                    return "";
                case "configureSystemBars":
                    configureSystemBars(context);
                    return "";
                case "insets":
                    return insets(context);
                default:
                    throw new IllegalArgumentException("unknown request: " + request);
            }
        } catch (Throwable error) {
            return "ERROR:" + error.getClass().getSimpleName() + ": " + error.getMessage();
        }
    }

    private static String emptyToNull(String value) {
        return (value == null || value.isEmpty()) ? null : value;
    }

    private static String parseBucket(String folderId) {
        if (folderId == null) {
            return null;
        }
        return folderId.startsWith("bucket:") ? folderId.substring(7) : folderId;
    }

    // --- permissions ---

    private static String permissionStatus(Context context) {
        boolean images;
        boolean video;
        boolean limited = false;
        if (Build.VERSION.SDK_INT >= 33) {
            images = context.checkSelfPermission(android.Manifest.permission.READ_MEDIA_IMAGES)
                    == android.content.pm.PackageManager.PERMISSION_GRANTED;
            video = context.checkSelfPermission(android.Manifest.permission.READ_MEDIA_VIDEO)
                    == android.content.pm.PackageManager.PERMISSION_GRANTED;
            limited = context.checkSelfPermission(
                            android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
                    == android.content.pm.PackageManager.PERMISSION_GRANTED;
        } else {
            images = context.checkSelfPermission(android.Manifest.permission.READ_EXTERNAL_STORAGE)
                    == android.content.pm.PackageManager.PERMISSION_GRANTED;
            video = images;
        }
        if (images || video) {
            if (Build.VERSION.SDK_INT >= 33 && limited && !images && !video) {
                return "limited";
            }
            return "authorized";
        }
        if (limited) {
            return "limited";
        }
        boolean asked = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getBoolean("asked_media", false);
        return asked ? "denied" : "notDetermined";
    }

    private static void requestPermissions(Context context) {
        if (!(context instanceof Activity)) {
            throw new IllegalStateException("context is not an Activity");
        }
        Activity activity = (Activity) context;
        List<String> permissions = new ArrayList<>();
        if (Build.VERSION.SDK_INT >= 33) {
            permissions.add(android.Manifest.permission.READ_MEDIA_IMAGES);
            permissions.add(android.Manifest.permission.READ_MEDIA_VIDEO);
            permissions.add(android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED);
        } else {
            permissions.add(android.Manifest.permission.READ_EXTERNAL_STORAGE);
        }
        permissions.add(android.Manifest.permission.ACCESS_MEDIA_LOCATION);
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putBoolean("asked_media", true)
                .apply();
        activity.runOnUiThread(() -> activity.requestPermissions(
                permissions.toArray(new String[0]), 1001));
    }

    // --- MediaStore ---

    private static Uri mediaUri() {
        return MediaStore.Files.getContentUri("external");
    }

    private static Uri itemUri(String localId) {
        return ContentUris.withAppendedId(mediaUri(), Long.parseLong(localId));
    }

    private static String bucketId(Cursor cursor, int column) {
        return "bucket:" + cursor.getLong(column);
    }

    private static String candidateJson(Cursor cursor) throws Exception {
        int idCol = cursor.getColumnIndexOrThrow("_id");
        int typeCol = cursor.getColumnIndexOrThrow("media_type");
        int nameCol = cursor.getColumnIndexOrThrow("_display_name");
        int mimeCol = cursor.getColumnIndexOrThrow("mime_type");
        int sizeCol = cursor.getColumnIndexOrThrow("_size");
        int takenCol = cursor.getColumnIndexOrThrow("datetaken");
        int modifiedCol = cursor.getColumnIndexOrThrow("date_modified");
        int bucketCol = cursor.getColumnIndexOrThrow("bucket_id");
        JSONObject object = new JSONObject();
        object.put("localId", Long.toString(cursor.getLong(idCol)));
        object.put("platform", "android");
        object.put("kind", cursor.getInt(typeCol) == MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO
                ? "video" : "photo");
        object.put("fileName", cursor.getString(nameCol) == null ? "" : cursor.getString(nameCol));
        object.put("mimeType", cursor.getString(mimeCol) == null ? "" : cursor.getString(mimeCol));
        object.put("sizeBytes", cursor.getLong(sizeCol));
        long taken = cursor.getLong(takenCol);
        if (!cursor.isNull(takenCol) && taken > 0) {
            object.put("takenAt", taken);
        }
        long modified = cursor.getLong(modifiedCol);
        if (!cursor.isNull(modifiedCol) && modified > 0) {
            object.put("modifiedAt", modified);
        }
        object.put("folderId", bucketId(cursor, bucketCol));
        return object.toString();
    }

    private static String[] projection() {
        return new String[] {
            "_id",
            "media_type",
            "_display_name",
            "mime_type",
            "_size",
            "datetaken",
            "date_modified",
            "bucket_id",
            "bucket_display_name",
            "relative_path"
        };
    }

    private static String folders(Context context) throws Exception {
        Map<String, JSONObject> byId = new LinkedHashMap<>();
        ContentResolver resolver = context.getContentResolver();
        try (Cursor cursor = resolver.query(
                mediaUri(),
                new String[] {
                    "bucket_id",
                    "bucket_display_name",
                    "relative_path"
                },
                "media_type IN (1,3)",
                null,
                "bucket_id ASC")) {
            if (cursor == null) {
                return "[]";
            }
            int bucketCol = cursor.getColumnIndexOrThrow("bucket_id");
            int nameCol = cursor.getColumnIndexOrThrow("bucket_display_name");
            int pathCol = cursor.getColumnIndexOrThrow("relative_path");
            while (cursor.moveToNext()) {
                long id = cursor.getLong(bucketCol);
                String key = "bucket:" + id;
                JSONObject entry = byId.get(key);
                if (entry == null) {
                    String name = cursor.getString(nameCol);
                    if (name == null || name.isEmpty()) {
                        name = "Folder " + id;
                    }
                    String path = cursor.getString(pathCol);
                    boolean camera = "Camera".equalsIgnoreCase(name)
                            || (path != null && path.toLowerCase().startsWith("dcim/camera"));
                    entry = new JSONObject();
                    entry.put("id", key);
                    entry.put("name", name);
                    entry.put("assetCount", 0);
                    entry.put("isCamera", camera);
                    byId.put(key, entry);
                }
                entry.put("assetCount", entry.getInt("assetCount") + 1);
            }
        }
        JSONArray array = new JSONArray();
        for (JSONObject entry : byId.values()) {
            array.put(entry);
        }
        return array.toString();
    }

    private static long count(Context context, String folderId) {
        String bucket = parseBucket(folderId);
        String selection = bucket == null
                ? "media_type IN (1,3)"
                : "media_type IN (1,3) AND bucket_id = ?";
        String[] args = bucket == null ? null : new String[] { bucket };
        try (Cursor cursor = context.getContentResolver().query(
                mediaUri(), new String[] { "_id" }, selection, args, null)) {
            return cursor == null ? 0 : cursor.getCount();
        }
    }

    private static String page(Context context, String folderId, long offset, int limit)
            throws Exception {
        String bucket = parseBucket(folderId);
        String selection = bucket == null
                ? "media_type IN (1,3)"
                : "media_type IN (1,3) AND bucket_id = ?";
        String[] args = bucket == null ? null : new String[] { bucket };
        JSONArray array = new JSONArray();
        try (Cursor cursor = context.getContentResolver().query(
                mediaUri(),
                projection(),
                selection,
                args,
                "COALESCE(datetaken, date_modified) DESC, _id DESC")) {
            if (cursor == null) {
                return "[]";
            }
            if (offset > 0) {
                if (!cursor.moveToPosition((int) offset)) {
                    return "[]";
                }
            } else if (!cursor.moveToFirst()) {
                return "[]";
            }
            for (int count = 0; count < limit && !cursor.isAfterLast(); count++) {
                array.put(new JSONObject(candidateJson(cursor)));
                cursor.moveToNext();
            }
        }
        return array.toString();
    }

    private static String scanNew(Context context, String folderIdsCsv, long sinceMillis)
            throws Exception {
        String[] buckets = null;
        if (folderIdsCsv != null && !folderIdsCsv.isEmpty()) {
            String[] parts = folderIdsCsv.split(",");
            List<String> list = new ArrayList<>();
            for (String part : parts) {
                String bucket = parseBucket(part);
                if (bucket != null && !bucket.isEmpty()) {
                    list.add(bucket);
                }
            }
            if (!list.isEmpty()) {
                buckets = list.toArray(new String[0]);
            }
        }
        StringBuilder selection = new StringBuilder("media_type IN (1,3)");
        List<String> args = new ArrayList<>();
        if (buckets != null) {
            selection.append(" AND bucket_id IN (");
            for (int i = 0; i < buckets.length; i++) {
                if (i > 0) {
                    selection.append(",");
                }
                selection.append("?");
                args.add(buckets[i]);
            }
            selection.append(")");
        }
        if (sinceMillis >= 0) {
            selection.append(" AND date_modified > ?");
            args.add(Long.toString(sinceMillis));
        }
        JSONArray array = new JSONArray();
        try (Cursor cursor = context.getContentResolver().query(
                mediaUri(),
                projection(),
                selection.toString(),
                args.isEmpty() ? null : args.toArray(new String[0]),
                "date_modified ASC, _id ASC")) {
            if (cursor == null) {
                return "[]";
            }
            while (cursor.moveToNext()) {
                array.put(new JSONObject(candidateJson(cursor)));
            }
        }
        return array.toString();
    }

    private static String fileFor(Context context, String localId) throws Exception {
        Uri uri = itemUri(localId);
        File dir = new File(context.getCacheDir(), "photox-source");
        if (!dir.exists()) {
            dir.mkdirs();
        }
        File out = new File(dir, "source-" + localId + ".bin");
        File tmp = new File(dir, "source-" + localId + ".tmp");
        try (InputStream input = context.getContentResolver().openInputStream(uri);
                OutputStream output = new FileOutputStream(tmp)) {
            if (input == null) {
                return "";
            }
            byte[] buffer = new byte[256 * 1024];
            int read;
            while ((read = input.read(buffer)) > 0) {
                output.write(buffer, 0, read);
            }
            output.flush();
        }
        if (out.exists()) {
            out.delete();
        }
        if (!tmp.renameTo(out)) {
            throw new IllegalStateException("could not move source spool");
        }
        return out.getAbsolutePath();
    }

    private static String thumbnailFor(Context context, String localId, int size) throws Exception {
        Uri uri = itemUri(localId);
        Bitmap bitmap = null;
        if (Build.VERSION.SDK_INT >= 29) {
            bitmap = context.getContentResolver().loadThumbnail(uri, new Size(size, size), null);
        }
        if (bitmap == null) {
            return "";
        }
        File dir = new File(context.getCacheDir(), "photox-thumbs");
        if (!dir.exists()) {
            dir.mkdirs();
        }
        File out = new File(dir, "thumb-" + localId + "-" + size + ".jpg");
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        bitmap.compress(Bitmap.CompressFormat.JPEG, 85, bytes);
        try (FileOutputStream file = new FileOutputStream(out)) {
            file.write(bytes.toByteArray());
        }
        return out.getAbsolutePath();
    }

    private static String playableUri(Context context, String localId) {
        return itemUri(localId).toString();
    }

    // --- secure storage ---

    private static SecretKey secretKey() throws Exception {
        KeyStore keyStore = KeyStore.getInstance("AndroidKeyStore");
        keyStore.load(null);
        if (!keyStore.containsAlias(KEY_ALIAS)) {
            KeyGenerator generator = KeyGenerator.getInstance(
                    "AES", "AndroidKeyStore");
            if (Build.VERSION.SDK_INT >= 23) {
                generator.init(new android.security.keystore.KeyGenParameterSpec.Builder(
                                KEY_ALIAS,
                                android.security.keystore.KeyProperties.PURPOSE_ENCRYPT
                                        | android.security.keystore.KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(android.security.keystore.KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(
                                android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE)
                        .build());
            }
            return generator.generateKey();
        }
        return (SecretKey) keyStore.getKey(KEY_ALIAS, null);
    }

    private static String secureRead(Context context) throws Exception {
        SharedPreferences prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String stored = prefs.getString(SESSION_KEY, null);
        if (stored == null || stored.isEmpty()) {
            return "";
        }
        byte[] payload = Base64.getDecoder().decode(stored);
        if (payload.length < 13) {
            return "";
        }
        byte[] iv = new byte[12];
        System.arraycopy(payload, 0, iv, 0, 12);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, secretKey(), new GCMParameterSpec(128, iv));
        byte[] plain = cipher.doFinal(payload, 12, payload.length - 12);
        return new String(plain, StandardCharsets.UTF_8);
    }

    private static void secureWrite(Context context, String raw) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, secretKey());
        byte[] iv = cipher.getIV();
        byte[] encrypted = cipher.doFinal(raw.getBytes(StandardCharsets.UTF_8));
        byte[] payload = new byte[12 + encrypted.length];
        System.arraycopy(iv, 0, payload, 0, 12);
        System.arraycopy(encrypted, 0, payload, 12, encrypted.length);
        String stored = Base64.getEncoder().encodeToString(payload);
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putString(SESSION_KEY, stored)
                .apply();
    }

    private static void secureClear(Context context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .remove(SESSION_KEY)
                .apply();
    }

    // --- connectivity / power ---

    private static boolean isUnmetered(Context context) {
        ConnectivityManager manager =
                (ConnectivityManager) context.getSystemService(Context.CONNECTIVITY_SERVICE);
        if (manager == null) {
            return false;
        }
        Network network = manager.getActiveNetwork();
        if (network == null) {
            return false;
        }
        NetworkCapabilities caps = manager.getNetworkCapabilities(network);
        return caps != null && caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
    }

    private static boolean isCharging(Context context) {
        BatteryManager manager =
                (BatteryManager) context.getSystemService(Context.BATTERY_SERVICE);
        if (manager == null) {
            return false;
        }
        return manager.isCharging();
    }

    private static String insets(Context context) {
        if (!(context instanceof Activity)) {
            return "0,0,0,0";
        }
        Activity activity = (Activity) context;
        final String[] result = { "0,0,0,0" };
        final java.util.concurrent.CountDownLatch latch =
                new java.util.concurrent.CountDownLatch(1);
        activity.runOnUiThread(() -> {
            try {
                android.view.WindowInsets insets =
                        activity.getWindow().getDecorView().getRootWindowInsets();
                if (insets != null) {
                    android.graphics.Insets bars = insets.getInsets(
                            android.view.WindowInsets.Type.statusBars()
                                    | android.view.WindowInsets.Type.navigationBars());
                    float density = activity.getResources().getDisplayMetrics().density;
                    result[0] = Math.round(bars.top / density)
                            + "," + Math.round(bars.bottom / density)
                            + "," + Math.round(bars.left / density)
                            + "," + Math.round(bars.right / density);
                }
            } finally {
                latch.countDown();
            }
        });
        try {
            latch.await(1, java.util.concurrent.TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
        return result[0];
    }

    private static void configureSystemBars(Context context) {
        if (!(context instanceof Activity)) {
            return;
        }
        Activity activity = (Activity) context;
        activity.runOnUiThread(() -> {
            android.view.Window window = activity.getWindow();
            window.clearFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN);
            window.getDecorView().setSystemUiVisibility(0);
            if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowInsetsController controller = window.getInsetsController();
                if (controller != null) {
                    controller.show(android.view.WindowInsets.Type.systemBars());
                    controller.setSystemBarsAppearance(
                            0,
                            android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                                    | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
                }
            }
            window.setStatusBarColor(android.graphics.Color.BLACK);
            window.setNavigationBarColor(android.graphics.Color.BLACK);
            if (Build.VERSION.SDK_INT >= 29) {
                window.setNavigationBarContrastEnforced(true);
                window.setStatusBarContrastEnforced(true);
            }
        });
    }

    private static void setAwake(Context context, boolean awake) {
        if (!(context instanceof Activity)) {
            return;
        }
        Activity activity = (Activity) context;
        activity.runOnUiThread(() -> {
            if (awake) {
                activity.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                activity.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }
}
