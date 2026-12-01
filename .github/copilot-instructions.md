Sto sviluppando **AdwaGram** (`io.github.adwagram.AdwaGram`), un client Telegram nativo per **GNOME** scritto in **Rust** usando **GTK4** e **Libadwaita**, integrato con **TDLib** (`libtdjson`).

### Contesto del progetto e scelte architetturali
- **Obiettivo finale:** client Telegram pulito, veloce e reattivo, con futura distribuzione tramite **Flatpak** e **AppImage**.
- **Ambiente di sviluppo:** Fedora 45 con GNOME, `rustc`/`cargo`, `gtk4` (`0.9`), `libadwaita` (`0.7`, feature `v1_5`).
- **Scelte di design:**
  - Rust è stato scelto per prestazioni native senza GC, sicurezza della memoria e gestione pulita della concorrenza.
  - UI basata su `AdwNavigationSplitView` (`NavigationPage`, `ToolbarView`, `HeaderBar`, `AdwAvatar`, `StatusPage`, `ListBox` / `GtkListView`), adattiva per schermi larghi e stretti.
  - Integrazione TDLib tramite un thread dedicato alla ricezione (`td_receive`) che comunica con il main loop di GTK4 tramite canali asincroni (`glib::MainContext` / `async-channel`), evitando di bloccare l'UI.
  - Credenziali Telegram (`TG_API_ID` / `TG_API_HASH`) mai hardcoded nel repo pubblico ma lette da variabili d'ambiente.

### Convenzioni e vincoli operativi
- **Internazionalizzazione (`gettext`):** ogni stringa visibile all'utente (etichette, tooltip, stati, errori, voci di menu) deve usare `gettext` tramite il modulo `src/i18n.rs`.
- **Sicurezza dati TDLib:** non usare `.unwrap()` o `.expect()` durante il parsing dei payload JSON di TDLib (`serde_json::Value`) o su percorsi di file locali; gestisci sempre campi opzionali o mancanti in modo sicuro (`Option` / `Result`).
- **Stabilità UI e CSS:** non modificare `sidebar.css` né occuparti dei warning del parser CSS di GTK4 salvo richiesta esplicita; mantieni tutte le modifiche ai widget sul thread principale GTK4.
- **Modularità:** mantieni il codice Rust modulare, idiomatico e ben tipizzato, senza introdurre dipendenze superflue. Quando suggerisci modifiche o nuovi moduli, spiega brevemente il perché delle scelte (ownership/borrowing, thread-safety con GTK4, compatibilità Libadwaita).