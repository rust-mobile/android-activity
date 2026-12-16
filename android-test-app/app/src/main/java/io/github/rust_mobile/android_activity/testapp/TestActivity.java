package io.github.rust_mobile.android_activity.testapp;

import android.content.Intent;

public final class TestActivity extends BaseActivity {
    static {
        System.loadLibrary("main");
    }

    private native String nativeRunTest(int index);
    private native void nativeOnNewIntent(Intent intent);
    private native void nativeLifecycle(String event);

    public String runId() {
        String id = getIntent().getStringExtra("run");
        return id == null ? "manual" : id;
    }

    public String scenario() {
        String name = getIntent().getStringExtra("scenario");
        return name == null ? "" : name;
    }

    // Called from android_on_create on the Java main thread. Exercise the
    // generated native methods, including an error followed by successful calls.
    public String runChecks() {
        try {
            nativeRunTest(-1);
            throw new AssertionError("Expected a native exception");
        } catch (RuntimeException expected) {
            if (!expected.toString().contains("invalid check index")) throw expected;
        }

        StringBuilder report = new StringBuilder();
        for (int index = 0; ; index++) {
            String result = nativeRunTest(index);
            if (result == null) return report.toString();
            report.append(result.replace('\n', ' ')).append('\n');
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        nativeOnNewIntent(intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        nativeLifecycle("resume " + BaseActivity.class.getSuperclass().getName());
    }

    @Override
    protected void onPause() {
        nativeLifecycle("pause");
        super.onPause();
    }
}
