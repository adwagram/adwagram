# AdwaGram

Client Telegram nativo per GNOME realizzato in **Rust**, **GTK4** e
**Libadwaita**, basato su **TDLib**. La build usa `GtkFileDialog` e richiede
GTK 4.10 o successivo.

## Requisiti su Fedora

```bash
sudo dnf install gtk4-devel libadwaita-devel glib2-devel pango-devel cairo-devel openssl-devel zlib-devel rust cargo rustfmt clippy gcc clang pkgconf
```

## Compilazione ed esecuzione

Installa TDLib e assicurati che `libtdjson` sia raggiungibile dal linker e dal
loader dinamico. Se la libreria si trova in un percorso personalizzato, imposta
`TDLIB_LIB_DIR` alla directory che contiene `libtdjson`.

Imposta le credenziali API ottenute da https://my.telegram.org senza inserirle
nel repository:

```bash
export TG_API_ID="..."
export TG_API_HASH="..."
export TDLIB_LIB_DIR="/percorso/alla/directory/lib" # facoltativo
cargo run
```

Al primo avvio, senza account salvati, l'app apre il wizard di accesso; con un
account già salvato mostra la vista principale. Gli errori di configurazione
sono mostrati nel wizard e nel terminale. L'handshake `setTdlibParameters`
viene eseguito automaticamente prima di avviare l'autorizzazione.

## Notifiche desktop

Le notifiche GNOME richiedono che il desktop entry il cui nome corrisponde
all'ID dell'app sia installato. Per abilitarle durante lo sviluppo con
`cargo run`, registra il desktop entry del progetto nel profilo utente:

```bash
install -Dm644 data/io.github.adwagram.AdwaGram.desktop \
  "${XDG_DATA_HOME:-$HOME/.local/share}/applications/io.github.adwagram.AdwaGram.desktop"
```

Riavvia AdwaGram dopo averlo installato. Il file dichiara anche l'uso delle
notifiche per mostrarne la preferenza nel pannello GNOME. Nelle distribuzioni,
il desktop entry va installato nella directory `applications` di sistema
insieme all'eseguibile `adwagram`.

## Accesso e onboarding

Il wizard offre l'accesso con numero di telefono oppure tramite QR Code e
mostra i passaggi richiesti da TDLib: codice di verifica, password 2FA e
registrazione con nome e cognome. Per creare un nuovo account si può inserire
un numero non ancora registrato. Gli errori restituiti da Telegram sono
mostrati come notifiche; al completamento dell'autorizzazione viene aperta la
vista principale.

## Account e impostazioni

Il menu nella sidebar apre Impostazioni, da cui si possono aggiungere, attivare
o rimuovere account e modificare tema e comportamento dell'invio con Invio.
La sezione Account mostra nome e cognome, username Telegram e numero di
telefono, quando disponibili.
Ogni profilo usa un database e una cache separati sotto le directory XDG
`adwagram/account_N`; `accounts.json` memorizza i profili e l'account attivo.
La disconnessione invia `logOut` e rimuove il profilo solo dopo che TDLib
raggiunge `authorizationStateClosed`; i dati residui non vengono cancellati
automaticamente e gli identificativi account non vengono riutilizzati.
Anche per un account aggiuntivo sono richieste le stesse variabili `TG_API_ID`
e `TG_API_HASH`.

## Invio di immagini

Quando un'immagine viene inviata come foto, AdwaGram la prepara fuori dal
thread GTK e la converte in JPEG compatibile con i limiti di dimensione e
rapporto di Telegram; i JPEG già compatibili vengono mantenuti senza
ricompressione. PNG e altri formati decodificabili vengono quindi inviati come
foto, con trasparenza composta su sfondo bianco. I file temporanei restano
disponibili a TDLib fino al completamento o al fallimento dell'invio e poi
vengono rimossi. Se il formato non è decodificabile o la conversione fallisce,
l'errore viene mostrato nell'interfaccia.

## Lista chat

Dopo l'accesso, AdwaGram chiede a TDLib le prime 50 chat della lista principale
e mantiene in memoria titolo, anteprima, ordine e messaggi non letti per
ciascun account. Gli aggiornamenti TDLib modificano le righe della sidebar
senza ricreare la finestra; il badge appare solo per chat con messaggi non
letti e mostra `99+` oltre 99.

Per diagnosticare una sidebar vuota, avvia `cargo run` da un terminale e
controlla le righe `authorization ready`, `getChats response`, `chat update` e
`GTK sidebar updated`. Un `loadChats` con codice 404 indica normalmente che
TDLib ha raggiunto la fine della lista; gli altri errori riportano richiesta e
codice. I log diagnostici mostrano conteggi e stato dell'ordinamento, non titoli
o contenuti delle chat.

Per verificare l'handshake iniziale, imposta le due variabili d'ambiente e
avvia `cargo run`: il terminale mostrerà gli stati di autorizzazione TDLib.
La directory personalizzata di `libtdjson` può essere indicata con
`TDLIB_LIB_DIR` se il linker non la trova automaticamente.

## Traduzioni

Le stringhe nel codice Rust sono in inglese e vengono estratte nel template
gettext. Dalla radice del repository, rigenera il template dopo aver aggiunto o
modificato stringhe traducibili:

```bash
xgettext --no-git --language=Rust --from-code=UTF-8 \
  --package-name=adwagram --package-version=0.1.0 \
  --keyword=gettext --keyword=ngettext:1,2 --keyword=gettext_format:1 \
  --files-from=po/POTFILES --output=po/adwagram.pot
msgmerge --update --backup=none po/it.po po/adwagram.pot
```

Compila il catalogo italiano per l'esecuzione locale:

```bash
mkdir -p po/locale/it/LC_MESSAGES
msgfmt --check --check-format -o po/locale/it/LC_MESSAGES/adwagram.mo po/it.po
```

Il valore predefinito di `LOCALEDIR` punta a `po/locale`; per una build Flatpak
si può impostare a `/app/share/locale`. La variabile può anche essere
impostata all'avvio per puntare alla directory locale inclusa in un AppImage.
Per provare le due lingue:

```bash
LANG=it_IT.UTF-8 cargo run
LANG=C cargo run
```
