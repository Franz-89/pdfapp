# App per Windows e Linux: progetto della fase 2

Completa il [progetto generale](2026-12-27-pdf-app-design.md), che resta valido per regole sui file, strumenti, compressione e licenza. Francesco ha scelto questa fase il 2026-12-28 ("Windows e linux. Procedi"). Le scelte segnate **[mia]** sono di chi costruisce.

## Scopo

Dare a chi usa Windows o Linux la stessa app che oggi c'è solo per Mac: gli stessi undici strumenti, le stesse schermate, gli stessi testi, con l'aspetto e le abitudini del proprio sistema.

**Riuscita:** una persona installa l'app senza permessi di amministratore, trascina un PDF, sceglie uno strumento e trova il risultato accanto all'originale; l'app si apre in meno di 0,3 s.

**Fuori da questa fase:** strumenti nuovi, editor, OCR, HEIC fuori dal Mac, aggiornamenti automatici, firma dei programmi, negozi (Microsoft Store, Flathub). Nessuna release pubblica: prima serve il nome definitivo.

## Approcci considerati

| Come | Pro | Contro |
|---|---|---|
| **Logica dell'app in Rust, condivisa; interfacce native [scelto]** | le regole si scrivono una volta; ogni app disegna soltanto | c'è una parte nuova da provare bene |
| Riscrivere la logica del Mac in ogni app | parte subito | tre copie delle stesse regole, che con l'editor si allontanerebbero |
| Una sola interfaccia per Windows e Linux | meno codice | esclusa: Francesco ha scelto interfacce native |

## Architettura

```
app Mac          app Windows        app Linux        riga di comando
Swift/AppKit     Win32 + Direct2D   GTK4/libadwaita        |
    |                  |                 |                 |
    |                  +---- pdfapp-desk (nuovo) ----+     |
    |                                |                     |
    +-------- UniFFI -------- pdfapp-core ----------------+
                                     |
                          processi pdfapp-worker
```

### `pdfapp-desk`: quello che l'app sta facendo

Oggi nell'app Mac circa 1.600 righe di Swift non dipendono dall'aspetto. Passano in un crate Rust senza interfaccia, con lo stesso comportamento e gli stessi test:

- **scrivania:** file aggiunti, tolti, riordinati, annulla e ripeti; stato di ogni file (in lettura, pronto, con password, danneggiato);
- **fasi:** strumenti, opzioni, in corso, risultati, e come si passa dall'una all'altra;
- **opzioni:** valori, controlli e messaggi, ultime scelte ricordate, cartella di destinazione;
- **pagine:** modifiche di Organizza con annulla e ripeti, scelta delle pagine per Estrai, Ruota e Dividi;
- **anteprime:** quali pagine disegnare, in che ordine, quante tenere in memoria;
- **riepilogo:** titolo, avvisi, file riusciti e falliti, spazio risparmiato.

Regole del crate:
- gira sul thread dell'interfaccia e non lo blocca mai: il lavoro lento passa da un esecutore fornito dall'app, che riporta il risultato sul thread giusto;
- dice *che cosa* è cambiato, così l'app ridisegna solo quello;
- non conosce né GTK né Windows, e si prova su tutti e tre i sistemi senza schermo.

L'app Mac resta com'è: funziona e ha i suoi test. Passarla a `pdfapp-desk` è il primo lavoro da fare prima dell'editor, non parte di questa fase. **[mia]**

### Aspetto comune

Le tre app hanno le stesse schermate: a sinistra la scrivania con i fogli, a destra il pannello con ricerca, strumenti e opzioni; lo stesso verde; gli stessi testi dal core. Finestra, menu, scorciatoie, pulsanti, finestre di dialogo e carattere sono quelli del sistema. Tema chiaro e scuro seguono il sistema.

## App per Linux

- Rust con GTK4 e libadwaita, in `linux/`, con il proprio `Cargo.lock`: così chi compila il resto del progetto non deve avere GTK. **[mia]**
- Si distribuisce come **Flatpak**, per x86_64 e ARM64, come file nelle Releases. Il Flatpak porta con sé le versioni giuste di GTK e libadwaita su ogni distribuzione.
- **Accesso ai file:** il risultato va accanto all'originale, quindi il Flatpak chiede l'accesso ai file dell'utente. Senza, il portale darebbe all'app solo il singolo file e non la sua cartella. **[mia]**
- **Percorsi veri:** anche con quell'accesso, scelta dei file, trascinamento e "Apri con" possono consegnare un percorso del portale (`/run/user/.../doc/...`) che nasconde la cartella. L'app lo riporta al percorso vero; se non ci riesce, chiede dove salvare invece di fallire.
- Nessun permesso di rete.
- La prova (Fedora 45, GTK 4.24, libadwaita 1.10) disegna la prima finestra in 0,10-0,25 s nel contenitore.
- Una sola finestra: aprire altri PDF con l'app li aggiunge alla scrivania, come su Mac.

## App per Windows

- Rust con Win32, in `windows/`, per Windows 10 (22H2) e 11, x64 e ARM64.
- **Quasi tutto disegnato da noi** con Direct2D e DirectWrite: strumenti, scrivania, griglia, riepilogo, pulsanti, caselle, barra di avanzamento. La prova ha mostrato che nel tema scuro molti controlli di Windows restano bianchi o illeggibili (barra dei menu, avanzamento, pulsanti di scelta, intestazioni). **[mia]**
- **Restano controlli di Windows** quelli che nel tema scuro funzionano e che sarebbe un errore rifare: campi di testo e di password, elenchi a discesa, finestre per scegliere file e cartelle. Così scrittura, correzione, tastiere internazionali e password si comportano come ovunque. **[mia]**
- Niente barra dei menu: i comandi stanno in un pulsante menu, con le scorciatoie abituali.
- Ciò che disegniamo noi si descrive a Narrator con UI Automation. Fa parte del modo stesso di disegnare un elemento, non si aggiunge alla fine: un elemento senza nome e ruolo non si può creare.
- Il programma si chiama `pdfapp-desktop.exe`, perché `pdfapp.exe` è già la riga di comando.
- Segue la scala di ogni schermo, anche spostando la finestra fra schermi diversi.
- **Installazione:** un `.exe` per architettura, per il solo utente, senza amministratore, con disinstallazione normale; in più uno `.zip` da usare senza installare. L'app compare in "Apri con" per i PDF, ma non diventa il programma predefinito. **[mia]**
- Senza firma digitale, SmartScreen avvisa al primo avvio: si dichiara nel README.
- Una sola finestra, come sopra.

## Riga di comando

Chiesto da Francesco il 2026-12-28. Gli strumenti da riga di comando esistono dalla fase 1, ma nessun pacchetto li contiene. Chi installa l'app deve poter scrivere `pdfapp compress documento.pdf` nel terminale:

- **Mac:** il comando sta dentro l'app; una voce di menu lo collega a una cartella del PATH.
- **Windows:** l'installatore lo aggiunge al PATH dell'utente, senza amministratore, e lo toglie disinstallando.
- **Linux:** è nel Flatpak; chi lo vuole senza Flatpak usa l'archivio.
- **Server e script:** un archivio con la sola riga di comando per ogni sistema e architettura.

Il nome del comando segue quello dell'app: cambierà con il nome definitivo. **[mia]**

## Velocità

| Azione | Obiettivo |
|---|---|
| Avvio fino alla prima finestra disegnata | 0,3 s |
| Prima pagina visibile di un PDF da 100 pagine | 0,2 s |
| Scorrimento della griglia con 1.000 pagine | nessun fotogramma oltre 33 ms |

I tempi delle macchine di prova sono indicativi: si misurano e si scrivono, ma un superamento là non prova che un PC vero sia lento.

## Verifica

Non c'è un PC Windows né un PC Linux. Quindi:

- **`pdfapp-desk`:** test automatici sui tre sistemi, compresi tutti i casi già coperti dai test del Mac.
- **Linux:** contenitore Fedora con schermo virtuale: mouse e tastiera veri, schermate guardate, struttura letta dagli strumenti di accessibilità. Alla fine il Flatpak in una macchina virtuale con GNOME.
- **Windows:** macchine di GitHub, x64 e ARM64: l'app si avvia sul loro desktop, si pilota con mouse, tastiera e UI Automation, si fotografa e le schermate si guardano. La prova è riuscita: finestra, mouse, tastiera, UI Automation e cambio reale di scala al 150% e 175% funzionano su entrambe. Non hanno una scheda grafica: la velocità del disegno su un PC vero non si può misurare lì.
- Ogni PR passa da un revisore indipendente che prova a romperla.
- **Resta da provare a mano**, e va detto: un PC vero, Narrator e Orca all'ascolto, schermi di scala diversa affiancati, scala 200% e scheda grafica vera su Windows, tempi su hardware normale.

## Lasciato a chi costruisce

Grafica di dettaglio, struttura interna delle app, strumento per creare l'installatore, scorciatoie secondo le abitudini di ogni sistema.

## Com'è andata

Solo ciò che, costruendo, è risultato diverso da quanto scritto sopra.

- **L'app Mac non è rimasta del tutto com'era.** Ha avuto la voce di menu per la riga di comando e tre correzioni nate dalle altre app: il doppio clic su Avvia fermava il lavoro; cercando uno strumento Invio apriva il primo del catalogo e non il più adatto; annullare mentre si sceglievano le pagine toglieva il file. La logica resta in Swift.
- **L'annullamento vale anche per la scelta delle pagine** (Estrai, Ruota, Dividi), in `pdfapp-desk` e nel Mac: un clic di troppo cancellava l'intervallo scritto, e Annulla toglieva il documento.
- **Una pagina ha 60 secondi per essere disegnata.** Non era previsto: certe pagine non finiscono mai, e PDF in immagini restava in esecuzione per sempre.
- **Elenchi a discesa di Windows:** il controllo resta di Windows, ma le righe e il suggerimento dei campi li scrive l'app, perché quelli di Windows nel tema scuro non si leggevano.
- **Verde in Linux:** nel tema scuro è un po' diverso da quello del Mac, perché testo bianco sul verde e testo verde sul fondo scuro si leggano entrambi.
- **Trascinare i risultati fuori dalla finestra** si può su Mac e Linux, non su Windows.
- **Permessi del Flatpak:** non bastava l'accesso ai file dell'utente. Servono anche `/tmp` e `/var/tmp`, che quel permesso lascia fuori, e il dialogo con il gestore di file per "Mostra". Le cartelle che restano private alla sandbox (`/dev/shm`, `/etc`, `/usr`…) vengono rifiutate con il motivo: prima un risultato salvato lì risultava salvato e andava perso.
- **Il comando nel Flatpak si chiama `pdfapp-cli`**, perché `pdfapp` è il nome dell'app; chi vuole il nome solito usa un alias.
- **Nel PATH di Windows va solo la cartella `bin`,** con la sola riga di comando: con tutta la cartella del programma si esporrebbero anche l'app, il worker, il disinstallatore e `pdfium.dll`.
- **"Apri con" in Windows** vale per PDF, JPG e PNG, non solo per i PDF.
- **Nessun file nelle Releases:** i pacchetti sono per ora solo artefatti della CI, o si compilano.
- **L'obiettivo di scorrimento non è raggiunto ovunque:** in Linux, senza scheda grafica, su uno schermo 4K al 200% con la finestra a tutto schermo un fotogramma richiede circa 100 ms (le misure sono in [bench.md](../../bench.md)).
- **Suggerimenti in Windows anche per chi usa la tastiera:** appaiono accanto a ciò che ha la tastiera, dove coprono meno, e il mouse li attraversa. Esc li chiude; durante un lavoro Esc ferma anche il lavoro, come dice il suggerimento di "Ferma".
- **Ogni finestra di dialogo di Windows ha un thread suo.** Due di seguito sullo stesso thread: Windows a volte lascia la seconda invisibile, con l'app bloccata ad aspettarla (19 volte su 31 nelle prove; con un thread nuovo 0 su 60).
- **Il clic perso in Windows ARM non era dell'app:** due volte nelle prove, al primo clic dopo l'avvio. La causa si è trovata costruendo l'editor: una finestrella di Windows si era messa sopra l'app, e il clic era andato a lei. Le prove ora tolgono queste finestre e, se un clic non arriva, scrivono che cosa c'era sopra.
