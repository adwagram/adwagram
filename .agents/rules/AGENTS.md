---
name: AdwaGram Project Rules
description: Architettura, stack tecnico, mappa modulare (refactor/modularize) e vincoli operativi per AdwaGram (GTK4/Libadwaita + libtdjson)
alwaysApply: true
---

# Contesto Progetto: AdwaGram (`io.github.adwagram.AdwaGram` — `refactor/modularize`)

Client Telegram nativo per GNOME scritto in **Rust**, **GTK4** (`0.9`) e **Libadwaita** (`0.7`, feature `v1_5`), integrato direttamente con **`libtdjson`** (TDLib C API via FFI e JSON). Include integrazione desktop (`data/io.github.adwagram.AdwaGram.desktop`, `data/io.github.adwagram.AdwaGram.gschema.xml`, `build.rs`) e localizzazione gettext (`po/`, `src/i18n.rs`), con target di distribuzione **Flatpak** e **AppImage**.

## 1. Mappa dei Moduli (`src/`)
Rispetta rigorosamente la separazione dei layer introdotta nel branch `refactor/modularize`, mantenendo i moduli focalizzati e evitando file monolitici.

### Root (`src/`)
- `main.rs`: Bootstrap dell'applicazione (`adw::Application`), inizializzazione di `i18n` e avvio della finestra principale. Nessuna logica di business o UI dettagliata.
- `i18n.rs`: Unico punto di accesso per la configurazione e i wrapper di `gettext`. Usa sempre le funzioni/macro esportate qui per qualsiasi testo visibile all'utente (etichette, tooltip, stati, errori, menu) invece di chiamare `gettextrs` direttamente nei moduli.

### Dominio Telegram (`src/telegram/`) — Zero dipendenze da `gtk4` / `libadwaita`
Tutto ciò che sta in `src/telegram/` non deve importare `gtk4` o `libadwaita`, comunicando con il resto dell'app tramite tipi di dominio e canali asincroni:
- `ffi.rs`: Binding raw/unsafe verso `libtdjson` (`td_create_client_id`, `td_send`, `td_receive`) e conversioni a basso livello. Isola qui ogni blocco `unsafe`.
- `client.rs`: Ciclo di vita dell'istanza TDLib, loop di ricezione (`td_receive`) che inoltra gli eventi al `glib::MainContext` tramite `async-channel` senza bloccare il thread UI, e invio richieste.
- `receiver.rs`, `attachments.rs`, `helpers.rs`, `mod.rs`: Ricezione/instradamento grezzo, gestione allegati, utility e re-export (`pub(crate)`).
- `accounts/`: `mod.rs`, `types.rs`, `storage.rs`, `tests.rs` (gestione sessioni multi-account, autenticazione, persistenza e test).
- `messages/`: `mod.rs`, `builders.rs`, `parser.rs`, `store.rs`, `tests.rs` (costruzione, parsing, archiviazione messaggi e test).
- `models/`: `mod.rs`, `auth.rs`, `message.rs`, `user.rs`, `tests.rs` e `chat/` (`mod.rs`, `item.rs`, `store.rs`) — struct ed enum Rust puri e idiomatici.

### Controller / Coordinatore Applicativo (`src/app/`)
Coordina stato, casi d'uso e flussi tra `telegram/` e `ui/`:
- `mod.rs`, `state.rs`, `actions.rs`, `helpers.rs`, `history.rs`, `media.rs`, `notifications.rs`, `replies.rs`, `settings.rs`: Stato applicativo (`ApplicationState`, `AccountSession`, `ReplyPreview`), azioni `gio::SimpleAction`, cronologia, media, notifiche, risposte e impostazioni.
- `accounts/`: `mod.rs`, `lifecycle.rs`, `profile.rs`, `session.rs` (ciclo di vita account, profilo e sessione).
- `chats/`: `mod.rs`, `list.rs`, `search.rs`, `users.rs` (lista chat, ricerca e profili utente).
- `messaging/`: `mod.rs`, `prepare.rs`, `send.rs`, `photo_send.rs`, `handlers.rs`, `actions.rs`, `updates.rs` (preparazione, invio, foto, handler, azioni e aggiornamenti messaggi).
- `updates/`: `mod.rs`, `errors.rs`, `tests.rs` (router aggiornamenti TDLib, gestione errori e test).

### Interfaccia Utente (`src/ui/`) — Solo presentazione GTK4 / Libadwaita sul main thread
I moduli in `src/ui/` consumano i modelli e gli stati esposti da `app/` e `telegram/` e inviano comandi/azioni senza chiamare direttamente `telegram::ffi`:
- `mod.rs`, `preferences.rs`: Re-export e finestra/dialog impostazioni (`AdwPreferencesDialog` / `AdwPreferencesWindow`).
- `chat_row.rs` + `chat_row.css`: Singolo elemento riga chat/messaggio (`AdwAvatar`, anteprime).
- `chat_view/`: `mod.rs`, `message_list.rs`, `message_actions.rs`, `document.rs`, `photo.rs`, `video.rs` + `chat_view.css` (vista conversazione attiva e relativi componenti multimediali/documenti).
- `login_wizard/`: `mod.rs`, `phone_step.rs`, `code_step.rs` (flusso guidato di autenticazione: telefono, codice, 2FA).
- `window/`: `mod.rs`, `sidebar.rs`, `account_switcher.rs`, `dialogs.rs`, `composer/` (`mod.rs`, `widget.rs`, `actions.rs`) e `attachments/` (`mod.rs`, `detection.rs`, `widget.rs`) — finestra principale (`AdwApplicationWindow`), `AdwNavigationSplitView`, sidebar, switcher account, dialog, composer e allegati.

## 2. Regole di Espansione e Refactoring Modulare
- **Modifiche focalizzate:** Durante il refactoring modulare, evita riscritture massicce non richieste o spostamenti di file non legati al task.
- **Riuso e coerenza con i sottomoduli:** Prima di creare nuovi file, verifica se la funzionalità appartiene a un sottomodulo già esistente (`app/messaging/`, `app/chats/`, `app/accounts/`, `ui/chat_view/`, `ui/window/composer/`, `ui/window/attachments/`, `telegram/messages/`, `telegram/accounts/`, `telegram/models/`).
- **Nuovi moduli per aree in crescita:** Se una funzionalità cresce (es. sticker, chiamate, contatti), crea un nuovo modulo dedicato in `telegram/`, `app/` e/o `ui/` anziché appesantire `window.rs`, `chat_view/mod.rs`, `messaging/send.rs`, `updates/mod.rs` o `client.rs`.
- **CSS per componente:** Ogni componente UI con stile custom deve avere il proprio file `.css` affiancato (come `chat_row.css` e `chat_view.css`) caricato tramite `gtk::CssProvider`.
- **Piano prima dell'esecuzione:** Per modifiche multi-file o su moduli estesi/critici (`app/updates/mod.rs`, `app/messaging/send.rs`, `ui/chat_view/mod.rs`, `ui/window/mod.rs`, `ui/window/sidebar.rs`), proponi prima un piano chiaro e circoscritto.

## 3. Vincoli Operativi Rigorosi
- **Zero `.unwrap()` / `.expect()` sui dati esterni:** Durante il parsing dei payload JSON di TDLib (`serde_json::Value`) o nella gestione di percorsi file locali, gestisci sempre campi mancanti o malformati in modo sicuro (`Option`, `Result`, `?`, `and_then`).
- **Sicurezza credenziali:** `TG_API_ID` e `TG_API_HASH` vanno letti a runtime (`std::env::var`) con fallback a compile-time (`option_env!`), mai hardcoded in chiaro nel codice sorgente.
- **Thread-safety GTK4:** Esegui ogni aggiornamento ai widget esclusivamente sul main thread di GLib; usa `glib::clone!(#[weak] obj, move || { ... })` (sintassi moderna `glib-rs 0.20+`).
- **Test e i18n:** Quando modifichi parser, store, modelli, account o updates, aggiorna o aggiungi unit test nei relativi moduli `tests.rs` ed esegui la verifica con `cargo test`; se aggiungi stringhe visibili all'utente, tieni presente il flusso di traduzione in `po/` e `src/i18n.rs`.
- **Stabilità CSS:** Non modificare `sidebar.css` e ignora i warning del parser CSS di GTK4 a meno che non venga richiesto esplicitamente.
- **Spiegazioni mirate:** Quando proponi modifiche architetturali o nuovi moduli, spiega brevemente (2-3 righe) il perché riguardo ownership/borrowing, thread-safety o compatibilità Libadwaita.

## 4. Riferimenti Documentazione Ufficiale
Quando hai dubbi sulle firme delle API o sui widget disponibili, consulta queste fonti (o usa Context7):
- GTK4 Rust (0.9+): https://docs.rs/gtk4/latest/gtk4/index.html
- Libadwaita Rust (0.7+, v1_5): https://docs.rs/libadwaita/latest/libadwaita/index.html
- GLib Rust (0.20+): https://docs.rs/glib/latest/glib/index.html
- GIO Rust: https://docs.rs/gio/latest/gio/index.html
- Serde JSON: https://docs.rs/serde_json/latest/serde_json/index.html
- Async Channel: https://docs.rs/async-channel/latest/async_channel/index.html