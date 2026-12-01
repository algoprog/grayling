package org.grayling.evals.app;

import android.os.Bundle;
import androidx.test.platform.app.InstrumentationRegistry;
import org.junit.Test;
import java.io.FileWriter;
import java.util.List;

/** Looks at the keyboard window: dumps it to files/probe.txt. Args: tap="x,y/x,y" (taps between dumps). */
public class ProbeTest {
    static String dump(Dev d, boolean compact) {
        List<Dev.N> ns = d.ime();
        if (!compact) return Dev.dump(ns);
        StringBuilder sb = new StringBuilder();
        if (ns == null) return "(none)\n";
        for (Dev.N n : ns) if ((n.text != null || n.desc != null) && n.visible) sb.append(n.id == null ? "" : n.id.replaceAll(".*[:/]", "")).append(" | ").append(n.text).append(" | ").append(n.desc).append(" | ").append(n.b.toShortString()).append(n.click ? " click" : "").append('\n');
        return sb.toString();
    }

    @Test public void probe() throws Exception {
        Bundle a = InstrumentationRegistry.getArguments();
        boolean compact = "1".equals(a.getString("compact"));
        Dev d = new Dev();
        d.launch();
        Thread.sleep(Long.parseLong(a.getString("wait", "3000")));
        try (FileWriter w = new FileWriter(d.ctx.getFilesDir() + "/probe.txt")) {
            w.write("box=" + d.boxText() + "\n");
            w.write(dump(d, compact));
            String taps = a.getString("tap", "");
            for (String t : taps.split("/")) {
                if (t.isEmpty()) continue;
                String[] p = t.split(",");
                d.tap(Integer.parseInt(p[0]), Integer.parseInt(p[1]));
                Thread.sleep(800);
                w.write("---- after tap " + t + "  box=" + d.boxText() + "\n");
                w.write(dump(d, compact));
            }
        }
        String lp = a.getString("longpress");
        if (lp != null) {   // "x,y": touch down, wait, dump the popup, shot, release
            String[] q = lp.split(",");
            int x = Integer.parseInt(q[0]), y = Integer.parseInt(q[1]);
            long t = android.os.SystemClock.uptimeMillis();
            android.view.MotionEvent e = android.view.MotionEvent.obtain(t, t, 0, x, y, 0); e.setSource(android.view.InputDevice.SOURCE_TOUCHSCREEN);
            d.ua.injectInputEvent(e, true);
            Thread.sleep(Long.parseLong(a.getString("lpwait", "900")));
            try (FileWriter w = new FileWriter(d.ctx.getFilesDir() + "/popup.txt")) { w.write(dump(d, compact)); }
            android.graphics.Bitmap b = d.ua.takeScreenshot();
            try (java.io.FileOutputStream o = new java.io.FileOutputStream(d.ctx.getFilesDir() + "/popup.png")) { b.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, o); }
            long t2 = android.os.SystemClock.uptimeMillis();
            android.view.MotionEvent u = android.view.MotionEvent.obtain(t, t2, 1, x, y, 0); u.setSource(android.view.InputDevice.SOURCE_TOUCHSCREEN);
            d.ua.injectInputEvent(u, true);
        }
        Thread.sleep(Long.parseLong(a.getString("hold", "0")));
    }
}
