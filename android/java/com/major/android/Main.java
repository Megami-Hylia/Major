package com.major.android;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.projection.MediaProjectionManager;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.io.IOException;
import java.security.GeneralSecurityException;

/** The only screen: state and share button, the PC, the video quality. */
public final class Main extends Activity {
    private static final int CONSENT = 1, NOTIFICATIONS = 2;

    private Store store;
    private Ui ui;
    private TextView title, text, problem, pcName, pcAddress;
    private View dot;
    private Button share, pair, change, forget;
    private LinearLayout form, computer;
    private EditText host, port, code;
    private boolean pairing;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        store = new Store(this);
        ui = new Ui(this);

        LinearLayout page = ui.column();
        page.setPadding(ui.dp(20), ui.dp(16), ui.dp(20), ui.dp(28));

        LinearLayout header = ui.row();
        ImageView logo = new ImageView(this);
        logo.setImageResource(R.drawable.logo);
        logo.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        header.addView(logo, new LinearLayout.LayoutParams(ui.dp(36), ui.dp(36)));
        TextView name = ui.text("Major", 20, R.color.ink, true);
        name.setPadding(ui.dp(12), 0, 0, 0);
        header.addView(name);
        page.addView(header);
        ui.add(page, ui.heading("Il tuo schermo sul PC", 28), 24);
        ui.add(page, ui.text("Sulla stessa rete Wi-Fi, senza cavi e senza account.", 15, R.color.muted, false), 4);

        LinearLayout status = ui.card(page, 20);
        LinearLayout line = ui.row();
        dot = new View(this);
        line.addView(dot, new LinearLayout.LayoutParams(ui.dp(10), ui.dp(10)));
        title = ui.text("", 18, R.color.ink, true);
        title.setPadding(ui.dp(10), 0, 0, 0);
        title.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        line.addView(title);
        status.addView(line);
        text = ui.text("", 15, R.color.muted, false);
        ui.add(status, text, 8);
        share = ui.button("Condividi schermo", true);
        share.setOnClickListener(view -> { if (Share.active()) Share.stop(this); else askNotifications(); });
        ui.add(status, share, 16);

        buildForm(ui.card(page, 16));
        buildQuality(ui.card(page, 16));

        LinearLayout notes = ui.card(page, 16);
        notes.addView(ui.heading("Buono a sapersi", 17));
        ui.add(notes, ui.text("Major trasmette solo il video: niente audio e nessun controllo remoto.\n\n"
            + "Android chiede il consenso a ogni condivisione. Le app protette, come quelle delle banche o dei film, appaiono nere sul PC.", 14, R.color.muted, false), 8);

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        // Readable on tablets and in landscape.
        Ui.Narrow narrow = new Ui.Narrow(this, ui.dp(600));
        narrow.addView(page);
        scroll.addView(narrow);
        // The frame takes the bars and the keyboard, so the page itself shrinks and Android scrolls to the field in use.
        FrameLayout frame = new FrameLayout(this);
        frame.setBackgroundColor(getColor(R.color.background));
        frame.addView(scroll);
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            frame.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
                return WindowInsets.CONSUMED;
            });
        }
        setContentView(frame);
        refresh();
    }

    private void buildForm(LinearLayout card) {
        computer = ui.column();
        computer.addView(ui.heading("Computer", 17));
        pcName = ui.text("", 18, R.color.ink, true);
        ui.add(computer, pcName, 10);
        pcAddress = ui.text("", 14, R.color.muted, false);
        ui.add(computer, pcAddress, 2);
        LinearLayout actions = ui.row();
        change = ui.button("Cambia associazione", false);
        change.setOnClickListener(view -> { form.setVisibility(form.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE); refresh(); });
        forget = ui.button("Dimentica", false);
        forget.setContentDescription("Dimentica questo PC");
        forget.setOnClickListener(view -> new AlertDialog.Builder(this, Ui.dialog(this))
            .setTitle("Dimenticare " + store.pcName() + "?")
            .setMessage("Per condividere di nuovo servirà un nuovo codice temporaneo del PC.")
            .setNegativeButton("Annulla", null)
            .setPositiveButton("Dimentica", (dialog, which) -> { store.forget(); refresh(); }).show());
        actions.addView(change, new LinearLayout.LayoutParams(0, ui.dp(48), 3));
        LinearLayout.LayoutParams second = new LinearLayout.LayoutParams(0, ui.dp(48), 2);
        second.leftMargin = ui.dp(10);
        actions.addView(forget, second);
        ui.add(computer, actions, 14);
        card.addView(computer);

        form = ui.column();
        form.addView(ui.heading("Associa il computer", 17));
        ui.add(form, ui.text("Sul PC apri Major e scegli «Ricevi da Android»: trovi lì indirizzo e codice.", 14, R.color.muted, false), 6);
        LinearLayout address = ui.row();
        LinearLayout left = ui.column(), right = ui.column();
        host = ui.field(left, "Indirizzo del PC", "192.168.1.20", 1);
        // The phone keyboard with digits has the dot, but a PC can also have a name.
        host.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        host.setImeOptions(EditorInfo.IME_ACTION_NEXT);
        port = ui.field(right, "Porta", "49977", 2);
        port.setInputType(InputType.TYPE_CLASS_NUMBER);
        port.setImeOptions(EditorInfo.IME_ACTION_NEXT);
        address.addView(left, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        LinearLayout.LayoutParams narrow = new LinearLayout.LayoutParams(ui.dp(96), ViewGroup.LayoutParams.WRAP_CONTENT);
        narrow.leftMargin = ui.dp(12);
        address.addView(right, narrow);
        ui.add(form, address, 14);
        LinearLayout codeBox = ui.column();
        code = ui.field(codeBox, "Codice temporaneo del PC", "ABCD-EFGH", 3);
        code.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        code.setImeOptions(EditorInfo.IME_ACTION_DONE);
        code.setTypeface(android.graphics.Typeface.MONOSPACE);
        ui.add(form, codeBox, 14);
        problem = ui.text("", 14, R.color.error, false);
        problem.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE);
        problem.setVisibility(View.GONE);
        ui.add(form, problem, 12);
        pair = ui.button("Associa", true);
        pair.setOnClickListener(view -> pair());
        ui.add(form, pair, 16);
        host.setText(store.host());
        port.setText(String.valueOf(store.port()));
        form.setVisibility(store.paired() ? View.GONE : View.VISIBLE);
        ui.add(card, form, 0);
    }

    private void buildQuality(LinearLayout card) {
        card.addView(ui.heading("Qualità video", 17));
        choice(card, "Lato massimo", "size", Store.SIZES, " px", 2);
        choice(card, "Bitrate", "bitrate", Store.BITRATES, " Mbps", 1);
        choice(card, "Frame rate massimo", "fps", Store.RATES, " fps", 1);
        ui.add(card, ui.text("Per la maggior parte delle reti vanno bene 1280 px, 4 Mbps e 30 fps. Le modifiche valgono dalla prossima condivisione.", 14, R.color.muted, false), 14);
    }

    private void choice(LinearLayout card, String label, String name, int[] values, String unit, int fallback) {
        String[] texts = new String[values.length];
        for (int i = 0; i < values.length; i++) texts[i] = values[i] + unit;
        ui.dropdown(card, label, texts, store.choice(name, fallback), index -> store.choose(name, index));
    }

    @Override protected void onStart() { super.onStart(); Share.changed = this::refresh; refresh(); }
    @Override protected void onStop() { Share.changed = null; super.onStop(); }

    // ----- association -----

    private void pair() {
        String address = host.getText().toString().trim(), secret = code.getText().toString();
        String number = port.getText().toString().trim();
        int colon = address.indexOf(':');
        if (colon > 0 && colon == address.lastIndexOf(':')) {
            number = address.substring(colon + 1);
            address = address.substring(0, colon);
        }
        int parsed = number.matches("\\d{1,5}") ? Integer.parseInt(number) : 0;
        if (address.isEmpty()) { complain("Inserisci l'indirizzo mostrato dal PC, per esempio 192.168.1.20."); host.requestFocus(); return; }
        if (parsed < 1 || parsed > 65535) { complain("La porta è un numero da 1 a 65535. Di solito è 49977."); port.requestFocus(); return; }
        if (secret.replaceAll("[\\s-]", "").length() != 8) { complain("Inserisci il codice completo di 8 caratteri mostrato dal PC."); code.requestFocus(); return; }
        complain(null);
        pairing = true;
        refresh();
        String target = address;
        new Thread(() -> {
            String error = null;
            try {
                String[] result = Native.pair(target, parsed, secret, Share.deviceName()).split("\n", 3);
                store.pair(target, parsed, result[0], result[1], result[2]);
            } catch (IOException failure) {
                error = failure.getMessage();
            } catch (GeneralSecurityException failure) {
                error = "Il telefono non riesce a custodire l'associazione. Riavvialo e riprova.";
            }
            String outcome = error;
            runOnUiThread(() -> {
                pairing = false;
                complain(outcome);
                if (outcome == null) {
                    code.setText("");
                    form.setVisibility(View.GONE);
                    getSystemService(android.view.inputmethod.InputMethodManager.class).hideSoftInputFromWindow(code.getWindowToken(), 0);
                }
                refresh();
            });
        }, "major-pair").start();
    }

    private void complain(String message) {
        problem.setText(message == null ? "" : message);
        problem.setVisibility(message == null ? View.GONE : View.VISIBLE);
    }

    // ----- sharing -----

    private void askNotifications() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, NOTIFICATIONS);
        } else {
            askConsent();
        }
    }

    /** Sharing works without notifications too: whatever the answer, go on. */
    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        if (request == NOTIFICATIONS) askConsent();
    }

    private void askConsent() {
        startActivityForResult(getSystemService(MediaProjectionManager.class).createScreenCaptureIntent(), CONSENT);
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == CONSENT && result == RESULT_OK && data != null) Share.start(this, data);
    }

    // ----- what is on screen -----

    private void refresh() {
        boolean paired = store.paired(), active = Share.active();
        String state, detail;
        int color = R.color.muted;
        if (Share.state == Native.CONNECTING) {
            state = "Verifica del computer…";
            detail = "Collegamento sicuro a " + store.pcName() + ".";
            color = R.color.accent;
        } else if (Share.state == Native.LIVE) {
            state = "Condivisione attiva";
            detail = store.pcName() + " sta mostrando il tuo schermo. Puoi usare le altre app.";
            color = R.color.accent;
        } else if (Share.state == Native.RECONNECTING) {
            state = "Rete persa · riconnessione";
            detail = "Major riprova da solo per circa un minuto e mezzo.";
            color = R.color.error;
        } else if (Share.state == Native.FAILED) {
            state = "Condivisione non riuscita";
            detail = Share.message;
            color = R.color.error;
        } else if (paired) {
            state = "Pronto per il collegamento";
            detail = "Apri «Ricevi da Android» su " + store.pcName() + ", poi condividi.";
        } else {
            state = "Nessun computer associato";
            detail = "Associa il computer qui sotto: basta farlo una volta.";
        }
        title.setText(state);
        text.setText(detail);
        dot.setBackground(ui.round(color, 0, 5));
        share.setText(active ? "Interrompi condivisione" : "Condividi schermo");
        share.setVisibility(paired || active ? View.VISIBLE : View.GONE);
        ui.style(share, !active);
        computer.setVisibility(paired ? View.VISIBLE : View.GONE);
        if (!paired) form.setVisibility(View.VISIBLE);
        form.setPadding(0, paired ? ui.dp(20) : 0, 0, 0);
        pcName.setText(store.pcName());
        pcAddress.setText(store.host() + " · porta " + store.port());
        change.setText(form.getVisibility() == View.VISIBLE ? "Chiudi associazione" : "Cambia associazione");
        for (Button button : new Button[] {change, forget, pair}) ui.enable(button, !active && !pairing);
        pair.setText(pairing ? "Associazione in corso…" : "Associa");
    }
}
