---
description: Piano e esecuzione controllata per il refactoring modulare di un file o sottomodulo in AdwaGram
---

Esegui un refactoring mirato e sicuro su un modulo o sottomodulo di AdwaGram (`refactor/modularize`), evitando riscritture ampie o modifiche non richieste ad altre aree:

1. **Analisi del perimetro e piano preliminare (prima di modificare il codice)**
   - Identifica il file o sottomodulo target (`src/telegram/`, `src/app/` o `src/ui/`), le sue responsabilità attuali e i moduli o sottomoduli esistenti che possono accogliere o riutilizzare la logica da estrarre.
   - Presenta un piano breve e circoscritto con file coinvolti, eventuali nuovi moduli e motivazione sintetica (2–3 righe) su ownership/borrowing, thread-safety GTK4 o compatibilità Libadwaita, e attendi conferma se il perimetro tocca moduli estesi o critici (`app/updates/mod.rs`, `app/messaging/send.rs`, `ui/chat_view/mod.rs`, `ui/window/mod.rs`, `ui/window/sidebar.rs`).

2. **Applicazione del refactor nel rispetto dei confini di layer**
   - Mantieni zero dipendenze da `gtk4` / `libadwaita` in `src/telegram/`, isola i blocchi `unsafe` in `src/telegram/ffi.rs` e aggiorna la UI sul main thread GLib usando `glib::clone!(#[weak] obj, move || { ... })`.
   - Evita `.unwrap()` e `.expect()` su payload JSON di TDLib (`serde_json::Value`) e percorsi file, usa i wrapper di `src/i18n.rs` per le stringhe visibili all'utente e aggiungi un file `.css` affiancato caricato via `gtk::CssProvider` se introduci un componente UI con stile custom (senza toccare `sidebar.css` se non richiesto).
   - Non ingrossare file esistenti quando la nuova logica cresce: crea o usa il sottomodulo appropriato e aggiorna i relativi `mod.rs` / re-export.

3. **Verifica post-refactor**
   - Aggiorna o aggiungi unit test nei moduli `tests.rs` rilevanti e verifica con `cargo check --all-targets` e `cargo test`.
   - Riassumi le modifiche effettuate, l'esito dei controlli e gli eventuali file `po/` o `tests.rs` da rifinire.