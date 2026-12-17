package io.github.rust_mobile.android_activity.testapp;

public final class RotationActivity extends TestActivity {
    @Override
    protected void onDestroy() {
        super.onDestroy();
        // The UI thread blocked inside super.onDestroy() in issue #196.
        nativeLifecycle("destroyed changingConfig=" + isChangingConfigurations());
    }
}
