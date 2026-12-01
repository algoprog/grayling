package org.grayling.evals.app;

import android.app.Activity;
import android.os.Bundle;
import android.text.InputType;
import android.view.Gravity;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.FrameLayout;

/** One multi-line EditText: no autofill, no capitalisation flags, nothing else. */
public class MainActivity extends Activity {
    public EditText box;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        box = new EditText(this);
        box.setContentDescription("box");
        box.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        // IME_FLAG_NO_PERSONALIZED_LEARNING: the keyboard learns nothing from what is typed here (Gboard: incognito)
        int opts = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;
        if (!getIntent().getBooleanExtra("learn", false)) opts |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        box.setImeOptions(opts);
        box.setImportantForAutofill(android.view.View.IMPORTANT_FOR_AUTOFILL_NO);
        box.setMinLines(6);
        box.setGravity(Gravity.TOP | Gravity.START);
        box.setTextSize(18);
        FrameLayout f = new FrameLayout(this);
        f.setFitsSystemWindows(true);
        f.addView(box, new FrameLayout.LayoutParams(-1, -2));
        setContentView(f);
        box.requestFocus();
    }
}
