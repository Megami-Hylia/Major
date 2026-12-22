package com.major.android;

import android.app.Activity;
import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.graphics.drawable.RippleDrawable;
import android.graphics.drawable.StateListDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.Spinner;
import android.widget.TextView;
import java.util.function.IntConsumer;

/** Major's look on Android's own controls. */
final class Ui {
    private final Activity activity;
    private final float density;

    Ui(Activity activity) {
        this.activity = activity;
        density = activity.getResources().getDisplayMetrics().density;
    }

    int dp(float value) { return Math.round(value * density); }

    static int dialog(Context context) {
        boolean night = (context.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        return night ? android.R.style.Theme_Material_Dialog_Alert : android.R.style.Theme_Material_Light_Dialog_Alert;
    }

    LinearLayout column() {
        LinearLayout layout = new LinearLayout(activity);
        layout.setOrientation(LinearLayout.VERTICAL);
        return layout;
    }

    LinearLayout row() {
        LinearLayout layout = new LinearLayout(activity);
        layout.setGravity(Gravity.CENTER_VERTICAL);
        return layout;
    }

    void add(LinearLayout parent, View view, int gap) {
        LinearLayout.LayoutParams place = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        place.topMargin = dp(gap);
        parent.addView(view, place);
    }

    LinearLayout card(LinearLayout parent, int gap) {
        LinearLayout card = column();
        card.setPadding(dp(18), dp(18), dp(18), dp(18));
        card.setBackground(round(R.color.surface, R.color.border, 16));
        add(parent, card, gap);
        return card;
    }

    TextView text(String value, int size, int color, boolean bold) {
        TextView text = new TextView(activity);
        text.setText(value);
        text.setTextSize(size);
        text.setTextColor(activity.getColor(color));
        text.setLineSpacing(0, 1.15f);
        if (bold) text.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return text;
    }

    TextView heading(String value, int size) {
        TextView text = text(value, size, R.color.ink, true);
        if (android.os.Build.VERSION.SDK_INT >= 28) text.setAccessibilityHeading(true);
        return text;
    }

    GradientDrawable round(int fill, int border, int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(activity.getColor(fill));
        shape.setCornerRadius(dp(radius));
        if (border != 0) shape.setStroke(dp(1), activity.getColor(border));
        return shape;
    }

    private Drawable pressed(Drawable content, int radius) {
        return new RippleDrawable(ColorStateList.valueOf(activity.getColor(R.color.ripple)), content, round(R.color.ink, 0, radius));
    }

    Button button(String value, boolean primary) {
        Button button = new Button(activity);
        button.setText(value);
        button.setAllCaps(false);
        button.setTextSize(15);
        button.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        button.setStateListAnimator(null);
        button.setMinHeight(dp(48));
        button.setPadding(dp(10), 0, dp(10), 0);
        style(button, primary);
        return button;
    }

    void style(Button button, boolean primary) {
        // Only when it changes: a new background would cut the touch ripple short.
        if (Boolean.valueOf(primary).equals(button.getTag())) return;
        button.setTag(primary);
        button.setTextColor(activity.getColor(primary ? R.color.primary_ink : R.color.ink));
        button.setBackground(pressed(round(primary ? R.color.primary : R.color.control, 0, 12), 12));
    }

    void enable(View view, boolean enabled) {
        view.setEnabled(enabled);
        view.setAlpha(enabled ? 1 : 0.45f);
    }

    private TextView label(LinearLayout parent, String value, int gap) {
        TextView label = text(value, 14, R.color.ink, false);
        add(parent, label, gap);
        return label;
    }

    EditText field(LinearLayout parent, String name, String hint, int id) {
        EditText field = new EditText(activity);
        // With an id Android keeps what was typed when the screen is rebuilt.
        field.setId(id);
        field.setHint(hint);
        field.setSingleLine();
        field.setTextSize(16);
        field.setTextColor(activity.getColor(R.color.ink));
        field.setHintTextColor(activity.getColor(R.color.muted) & 0x99FFFFFF);
        field.setPadding(dp(14), dp(12), dp(14), dp(12));
        field.setMinHeight(dp(50));
        StateListDrawable states = new StateListDrawable();
        GradientDrawable focused = round(R.color.background, R.color.accent, 10);
        focused.setStroke(dp(2), activity.getColor(R.color.accent));
        states.addState(new int[] {android.R.attr.state_focused}, focused);
        states.addState(new int[0], round(R.color.background, R.color.border, 10));
        field.setBackground(states);
        label(parent, name, 0).setLabelFor(id);
        add(parent, field, 6);
        return field;
    }

    void dropdown(LinearLayout parent, String name, String[] values, int selected, IntConsumer chosen) {
        Spinner spinner = new Spinner(activity, Spinner.MODE_DROPDOWN);
        ArrayAdapter<String> adapter = new ArrayAdapter<String>(activity, 0, values) {
            @Override public View getView(int position, View reused, ViewGroup owner) {
                TextView view = reused != null ? (TextView) reused : item(false);
                view.setText(getItem(position));
                return view;
            }
            @Override public View getDropDownView(int position, View reused, ViewGroup owner) {
                TextView view = reused != null ? (TextView) reused : item(true);
                boolean current = position == spinner.getSelectedItemPosition();
                view.setText(getItem(position));
                view.setBackground(pressed(round(current ? R.color.selected : R.color.surface, 0, 8), 8));
                view.setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, current ? R.drawable.ic_check : 0, 0);
                return view;
            }
        };
        LayerDrawable box = new LayerDrawable(new Drawable[] {round(R.color.background, R.color.border, 10), activity.getDrawable(R.drawable.ic_chevron)});
        box.setLayerGravity(1, Gravity.END | Gravity.CENTER_VERTICAL);
        box.setLayerInsetEnd(1, dp(12));
        box.setLayerSize(1, dp(20), dp(20));
        spinner.setBackground(pressed(box, 10));
        spinner.setPadding(0, 0, dp(36), 0);
        spinner.setPopupBackgroundDrawable(list());
        spinner.setDropDownWidth(ViewGroup.LayoutParams.MATCH_PARENT);
        spinner.setDropDownVerticalOffset(dp(54));
        spinner.setContentDescription(name);
        spinner.setAdapter(adapter);
        spinner.setSelection(Math.max(0, Math.min(selected, values.length - 1)), false);
        spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override public void onItemSelected(AdapterView<?> owner, View view, int position, long id) { chosen.accept(position); }
            @Override public void onNothingSelected(AdapterView<?> owner) {}
        });
        label(parent, name, 14);
        LinearLayout.LayoutParams place = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(50));
        place.topMargin = dp(6);
        parent.addView(spinner, place);
    }

    private Drawable list() {
        GradientDrawable shape = round(R.color.surface, R.color.border, 12);
        shape.setPadding(dp(6), dp(6), dp(6), dp(6));
        return shape;
    }

    private TextView item(boolean inList) {
        TextView view = text("", 16, R.color.ink, false);
        view.setGravity(Gravity.CENTER_VERTICAL);
        view.setPadding(dp(14), 0, dp(inList ? 12 : 0), 0);
        view.setLayoutParams(new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, inList ? dp(48) : ViewGroup.LayoutParams.MATCH_PARENT));
        return view;
    }

    /** Centres its content and never lets it grow wider than a comfortable line. */
    static final class Narrow extends FrameLayout {
        private final int limit;
        Narrow(Context context, int limit) { super(context); this.limit = limit; }
        @Override protected void onMeasure(int width, int height) {
            int side = Math.max(0, (MeasureSpec.getSize(width) - limit) / 2);
            if (getPaddingLeft() != side) setPadding(side, 0, side, 0);
            super.onMeasure(width, height);
        }
    }
}
