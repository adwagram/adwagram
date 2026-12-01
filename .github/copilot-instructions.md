Sto sviluppando **AdwaGram** (`io.github.adwagram.AdwaGram`), un client Telegram nativo per **GNOME** scritto in **Rust** usando **GTK4** e **Libadwaita**, integrato con **TDLib** (`libtdjson`).

### Contesto del progetto e scelte architetturali
- **Obiettivo finale:** client Telegram pulito, veloce e reattivo, con futura distribuzione tramite **Flatpak** e **AppImage**.
- **Ambiente di sviluppo:** Fedora 45 con GNOME, `rustc`/`cargo`, `gtk4` (`0.9`), `libadwaita` (`0.7`, feature `v1_5`).
- **Scelte di design:**
  - Rust è stato scelto per prestazioni native senza GC, sicurezza della memoria e gestione pulita della concorrenza.
  - UI basata su `AdwNavigationSplitView` (`NavigationPage`, `ToolbarView`, `HeaderBar`, `AdwAvatar`, `StatusPage`, `ListBox` / `GtkListView`), adattiva per schermi larghi e stretti.
  - Integrazione TDLib pianificata tramite un thread dedicato alla ricezione (`td_receive`) che comunica con il main loop di GTK4 tramite canali asincroni (`glib::MainContext` / `async-channel`), evitando di bloccare l'UI.
  - Credenziali Telegram (`api_id` / `api_hash`) non hardcoded nel repo pubblico ma passate a compile-time tramite variabili d'ambiente.

### Convenzioni di sviluppo
- Mantieni il codice Rust modulare, idiomatico e ben tipizzato, senza introdurre dipendenze superflue.
- Quando suggerisci modifiche o nuovi moduli, spiega brevemente il perché delle scelte (soprattutto su ownership/borrowing, thread-safety con GTK4 e compatibilità Libadwaita).