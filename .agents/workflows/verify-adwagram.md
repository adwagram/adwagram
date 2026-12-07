---
description: Verifica compilazione, unit test e aggiornamento stringhe i18n di AdwaGram
---

Esegui una verifica completa dello stato di AdwaGram dopo modifiche al codice, rispettando i vincoli architetturali del progetto (`refactor/modularize`):

1. **Verifica compilazione e dipendenze di layer**
   - Esegui `cargo check --all-targets` per verificare che non ci siano errori di compilazione o warning bloccanti.
   - Controlla che nessun modulo dentro `src/telegram/` importi `gtk4` o `libadwaita`.

2. **Esecuzione dei test unitari**
   - Esegui `cargo test` per validare i moduli di dominio e gestione eventi (`telegram/accounts/tests.rs`, `telegram/messages/tests.rs`, `telegram/models/tests.rs`, `app/updates/tests.rs`).
   - Se un test fallisce o hai introdotto nuova logica di parsing/store/update, proponi l'aggiornamento mirato dei test prima di chiudere il task.

3. **Controllo localizzazione (`po/` e `src/i18n.rs`)**
   - Se sono state aggiunte o modificate stringhe visibili all'utente nel codice Rust, verifica che usino i wrapper di `src/i18n.rs` e non chiamate dirette a `gettextrs`.
   - Controlla che i file modificati siano elencati in `po/POTFILES` e, se necessario, rigenera `po/adwagram.pot` e aggiorna `po/it.po` con `xgettext` / `msgmerge` senza rimuovere traduzioni esistenti.

4. **Riepilogo finale**
   - Riporta in modo sintetico l'esito di `cargo check`, `cargo test` ed eventuali file `.po` / `.pot` da aggiornare o committare.