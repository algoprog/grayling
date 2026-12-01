package org.grayling.evals.app;

import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Context;
import android.content.Intent;
import android.graphics.Rect;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.view.inputmethod.InputMethodManager;

import androidx.test.platform.app.InstrumentationRegistry;

import java.io.BufferedReader;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.util.ArrayList;
import java.util.List;

/** Access to the phone: the box, the keyboard's accessibility window, taps. */
public class Dev {
    /** One accessibility node of the keyboard window, flattened. */
    public static class N {
        public int depth;
        public String cls, id, text, desc;
        public Rect b = new Rect();
        public N() { }
        public boolean click, visible, enabled, selected, checked;
        public int children;
        public String label() { return text != null && !text.isEmpty() ? text : (desc != null ? desc : ""); }
        public int cx() { return b.centerX(); }
        public int cy() { return b.centerY(); }
        @Override public String toString() {
            return "  ".repeat(depth) + cls + " id=" + id + " text=" + q(text) + " desc=" + q(desc) + " " + b.toShortString()
                    + (click ? " click" : "") + (visible ? "" : " INVISIBLE") + (enabled ? "" : " disabled") + (selected ? " sel" : "")
                    + (checked ? " chk" : "");
        }
        static String q(String s) { return s == null ? "null" : "\"" + s.replace("\n", "\\n") + "\""; }
    }

    public final Instrumentation inst = InstrumentationRegistry.getInstrumentation();
    public final UiAutomation ua;
    public final Context ctx = inst.getTargetContext();
    public MainActivity act;

    public Dev() {
        ua = inst.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
        AccessibilityServiceInfo info = ua.getServiceInfo();
        info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                | AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS
                | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS;
        ua.setServiceInfo(info);
    }

    public String sh(String cmd) throws Exception {
        ParcelFileDescriptor p = ua.executeShellCommand(cmd);
        StringBuilder sb = new StringBuilder();
        try (BufferedReader r = new BufferedReader(new InputStreamReader(new ParcelFileDescriptor.AutoCloseInputStream(p), "UTF-8"))) {
            String l; while ((l = r.readLine()) != null) sb.append(l).append('\n');
        }
        return sb.toString();
    }

    public void launch() throws Exception {
        Intent i = new Intent(ctx, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        if ("1".equals(androidx.test.platform.app.InstrumentationRegistry.getArguments().getString("learn"))) i.putExtra("learn", true);
        act = (MainActivity) inst.startActivitySync(i);
        showKeyboard();
    }

    public void showKeyboard() throws Exception {
        inst.runOnMainSync(() -> {
            act.box.requestFocus();
            ((InputMethodManager) act.getSystemService(Context.INPUT_METHOD_SERVICE)).showSoftInput(act.box, 0);
        });
    }

    public String boxText() {
        final String[] r = new String[1];
        inst.runOnMainSync(() -> r[0] = act.box.getText().toString());
        return r[0];
    }

    public void setBox(String s) {
        inst.runOnMainSync(() -> {
            act.box.setText(s);
            act.box.setSelection(act.box.getText().length());
        });
    }

    /** The accessibility client caches node information until an event invalidates it; a keyboard that changes its strip without sending one looks stale. */
    public boolean freshen = true;
    private java.lang.reflect.Method clearCacheMethod; private boolean clearTried;
    private void clearCache() {
        if (!freshen) return;
        try {
            if (!clearTried) { clearTried = true; clearCacheMethod = UiAutomation.class.getDeclaredMethod("clearCache"); clearCacheMethod.setAccessible(true); }
            if (clearCacheMethod != null) clearCacheMethod.invoke(ua);
        } catch (Throwable t) { android.util.Log.w("keyeval", "clearCache not available: " + t); clearCacheMethod = null; }
    }

    /** The keyboard window as a flat list of nodes, or null when there is none. */
    public List<N> ime() {
        clearCache();
        List<AccessibilityWindowInfo> ws = ua.getWindows();
        if (ws == null) return null;
        for (AccessibilityWindowInfo w : ws) {
            if (w.getType() == AccessibilityWindowInfo.TYPE_INPUT_METHOD) {
                AccessibilityNodeInfo root = w.getRoot();
                if (root == null) return null;
                List<N> out = new ArrayList<>();
                walk(root, 0, out, null);
                return out;
            }
        }
        return null;
    }

    private void walk(AccessibilityNodeInfo n, int d, List<N> out, Rect parent) {
        N x = new N();
        x.depth = d;
        x.cls = n.getClassName() == null ? null : n.getClassName().toString();
        x.id = n.getViewIdResourceName();
        x.text = n.getText() == null ? null : n.getText().toString();
        x.desc = n.getContentDescription() == null ? null : n.getContentDescription().toString();
        n.getBoundsInScreen(x.b);
        // virtual key nodes of some keyboards (HeliBoard) report bounds relative to their parent view: shift them
        if (parent != null && !x.b.isEmpty() && !Rect.intersects(parent, x.b) && x.b.right <= parent.width() + 2 && x.b.bottom <= parent.height() + 2)
            x.b.offset(parent.left, parent.top);
        x.click = n.isClickable();
        x.visible = n.isVisibleToUser();
        x.enabled = n.isEnabled();
        x.selected = n.isSelected();
        x.checked = n.isChecked();
        x.children = n.getChildCount();
        out.add(x);
        for (int i = 0; i < n.getChildCount(); i++) {
            AccessibilityNodeInfo c = n.getChild(i);
            if (c != null) walk(c, d + 1, out, x.b);
        }
    }

    public void tap(int x, int y) {
        long t = SystemClock.uptimeMillis();
        MotionEvent dn = MotionEvent.obtain(t, t, MotionEvent.ACTION_DOWN, x, y, 0);
        dn.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        ua.injectInputEvent(dn, true);
        SystemClock.sleep(25);
        long t2 = SystemClock.uptimeMillis();
        MotionEvent up = MotionEvent.obtain(t, t2, MotionEvent.ACTION_UP, x, y, 0);
        up.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        ua.injectInputEvent(up, true);
        dn.recycle(); up.recycle();
    }

    public static String dump(List<N> ns) {
        StringBuilder sb = new StringBuilder();
        if (ns == null) return "(no keyboard window)\n";
        for (N n : ns) sb.append(n).append('\n');
        return sb.toString();
    }
}
