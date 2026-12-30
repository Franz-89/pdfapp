# App PDF (nome da scegliere): progetto della fase 1

Data: 2026-12-27. Stato: approvato il 2026-12-27.

Legenda: **[deciso]** = scelto da Francesco; **[proposta]** = scelta mia, correggibile.

## Scopo

Un programma desktop gratuito e aperto che fa quello che fa iLovePDF, ma sul proprio computer: molto veloce, su Windows, macOS e Linux. **[deciso]**

Perché, secondo la mia lettura **[proposta]**: avere quegli strumenti gratis, senza attese di caricamento e senza mandare i propri documenti a un sito.

## Obiettivi, esclusioni, fallimenti

Obiettivi della fase 1:
- core Rust, riga di comando e app per Mac con le funzioni base;
- fondamenta che reggano senza riscritture le altre due piattaforme e l'editor.

Esclusioni:
- Office (Word, Excel, PowerPoint), in entrambi i sensi **[deciso]**;
- riassunto e traduzione con AI, account, cloud **[proposta]**;
- nella fase 1: Windows, Linux, editor, OCR (vedi "Fasi").

Sarebbe un fallimento, anche con tutto funzionante:
- un'app lenta ad aprirsi o che si blocca durante un lavoro;
- un originale rovinato o sovrascritto;
- un file inviato in rete. L'app non apre connessioni: niente telemetria e niente controllo aggiornamenti nella fase 1.

## Approcci considerati

| | Vantaggi | Svantaggi |
|---|---|---|
| **A. Core Rust + tre interfacce native (scelto, [deciso])** | avvio rapido, aspetto nativo, struttura già usata in Lanterna | parti dell'interfaccia scritte tre volte |
| B. Core Rust + Tauri | una sola interfaccia | meno nativa, in genere più memoria |
| C. Tutto Rust con toolkit tipo iced | un linguaggio e un'interfaccia | non sembra nativa, accessibilità più debole |

## Licenza

- Codice nostro: **0BSD** **[deciso]**. I contributi esterni entrano con la stessa licenza (scritto in `CONTRIBUTING.md`).
- Dipendenze: solo licenze permissive (MIT, Apache-2.0, BSD e simili) nel codice incluso. Niente GPL o AGPL, quindi niente MuPDF. Un controllo automatico in CI (`cargo-deny`) lo verifica.
- Prima eccezione **[deciso]**: UniFFI, che genera il collegamento tra Swift e Rust nell'app Mac, è sotto **MPL-2.0**. Vale solo per i suoi file, che usiamo senza modificarli, e non pone condizioni sul nostro codice. L'app ne include il testo e l'indirizzo dei sorgenti.
- Seconda eccezione **[deciso il 2026-12-30]**: i font inclusi per l'editor sono sotto **OFL 1.1** ([progetto dell'editor](2026-12-30-page-editor-design.md)). Vale solo per i file dei font.
- L'app include i testi delle licenze di terzi, raggiungibili dal menu.

## Architettura

```
app Mac (Swift/AppKit)      riga di comando
        | UniFFI                  |
        +-----------+-------------+
                    |
              core (Rust)
   catalogo strumenti, lavori, impostazioni, testi
                    |
        processi di lavoro (N, in parallelo)
           qpdf   PDFium   immagini
```

### Core
Unico posto con la logica. Contiene:
- **Catalogo strumenti:** ogni strumento dichiara identificatore, nome, descrizione, tipi di file accettati, numero minimo e massimo di file e opzioni. Tipi di opzione: scelta, numero con limiti, sì/no, testo, password, intervallo di pagine. Le interfacce disegnano il pannello delle opzioni leggendo il catalogo.
- **Lavori:** coda, avanzamento, annullamento, esito per ogni file.
- **Testi:** nomi e messaggi tradotti stanno nel core, così le tre app dicono le stesse cose. Fase 1: italiano e inglese; lingua del sistema, altrimenti inglese.
- **Impostazioni:** cartella di destinazione e ultime opzioni usate. Mai le password.

### Processi di lavoro
Ogni PDF viene aperto solo in processi separati, mai dentro l'app. Motivi: PDFium non si può usare da più thread insieme, e un PDF corrotto o malevolo deve far cadere un processo, non l'app.
- Numero massimo: core della CPU meno uno, minimo uno, ridotto se la memoria libera è poca.
- Un processo caduto fa fallire solo il suo file, con un messaggio chiaro; ne parte un altro.
- Ogni richiesta elenca esattamente i file da leggere e quelli temporanei da scrivere, e il processo li apre in un solo punto del codice: così in seguito si potrà aggiungere la sandbox di ogni sistema. Nella fase 1 basta la separazione dei processi.
- Annullare un lavoro termina il processo ed elimina i suoi file temporanei.

### Motori
| Compito | Motore |
|---|---|
| struttura: unire, dividere, ruotare, password, riparare | qpdf |
| disegnare pagine, estrarre testo | PDFium |
| creare PDF da immagini | codice nostro sopra qpdf: i JPG restano identici |
| ricomprimere immagini | codice nostro + `jpeg-encoder` (Leggera e Consigliata) o `mozjpeg-rs` (Forte) per scrivere, `zune-jpeg` per leggere |

**Due scrittori di JPEG.** La velocità viene prima: Leggera e Consigliata usano `jpeg-encoder`. Forte, dove si chiede esplicitamente il file più piccolo, usa `mozjpeg-rs`, una riscrittura in Rust di mozjpeg: a parità di qualità (SSIM e SSIMULACRA2) fa file in media del 12-15% più piccoli, ma scrive più lentamente, usa più memoria e le pagine si disegnano più lentamente. La sua qualità 67 corrisponde alla 55 della tabella dei livelli. La libreria C di mozjpeg non si può usare: definisce le stesse funzioni della libjpeg che qpdf compila nello stesso programma, ne resta una copia sola e qpdf non legge più i JPEG (provato su macOS).

Ogni motore sta dietro un'interfaccia interna, per poterlo cambiare (per esempio PDFium con hayro, tutto Rust, quando sarà maturo).

### Interfacce
Specifico per piattaforma: finestra, trascinamento, griglia delle pagine, visualizzatore, menu. Tutto il resto arriva dal core.

## Regole sui file

- L'originale non viene mai modificato né sovrascritto.
- Il risultato va accanto all'originale con un suffisso (`contratto-compresso.pdf`), oppure nella cartella scelta. Se il nome esiste, si aggiunge ` (2)`, ` (3)`.
- Si scrive in un file temporaneo nella cartella di destinazione, poi lo si rinomina: niente file a metà.
- **PDF con password:** l'app la chiede. Il risultato conserva protezione, password e restrizioni dell'originale così come sono, tranne per "Togli password". Fa eccezione Unisci: se almeno un file è protetto, il risultato è senza password; l'app lo dice prima e propone di metterne una nuova.
- **Cosa deve sopravvivere [proposta]:** segnalibri, link interni, moduli e metadati, anche unendo e dividendo; ciò che punta a pagine non più presenti viene tolto. qpdf da solo non basta: per segnalibri e destinazioni serve codice nostro. I tag di accessibilità si conservano nelle operazioni su un solo file intero; unendo o dividendo possono andare persi. La conformità PDF/A non è garantita. In entrambi i casi l'app avvisa.
- **PDF firmati:** quasi ogni operazione invalida la firma. L'app avvisa prima di procedere.
- **Più file:** se uno fallisce, gli altri continuano; alla fine c'è l'elenco degli esiti.

## Funzioni della fase 1

| Strumento | Comportamento |
|---|---|
| **Unisci** | più PDF e immagini, ordine modificabile, segnalibri conservati, campi dei moduli rinominati in caso di conflitto |
| **Dividi** | per intervalli (`1-3, 5, 8-`) o ogni N pagine |
| **Organizza** | griglia: sposta, ruota, elimina, inserisce pagine da un altro PDF; annulla e ripeti |
| **Estrai** | le pagine scelte in un solo PDF, oppure un PDF per pagina |
| **Ruota** | tutte le pagine o un intervallo, 90/180/270° |
| **Comprimi** | tre livelli (sotto) |
| **Immagini → PDF** | JPG e PNG, più HEIC (foto iPhone) solo su Mac tramite il sistema; rispetta l'orientamento della foto; pagina A4, Letter o grande come l'immagine; margini; orientamento automatico. I JPG entrano senza ricompressione, gli HEIC diventano JPG |
| **PDF → immagini** | JPG o PNG a 150 o 300 dpi, oppure estrazione delle immagini contenute |
| **Proteggi** | password di apertura, AES-256 |
| **Togli password** | serve la password. Se il file si apre senza e ha solo restrizioni (stampa, copia), le rimuove ricordando che bisogna averne il diritto. Nessun tentativo di indovinare password |
| **Ripara** | recupera quanto possibile e dice quante pagine ha recuperato |

**Compressione [proposta]**

| Livello | Risoluzione massima immagini | Qualità JPEG |
|---|---|---|
| Leggera | 220 dpi | 85 |
| Consigliata | 150 dpi | 75 |
| Forte | 100 dpi | 55 |

- Elimina anche dati duplicati o inutilizzati e comprime la struttura.
- Un'immagine si sostituisce solo se la nuova versione è più piccola. Si ricomprimono solo immagini RGB e in scala di grigi. Restano intatte quelle CMYK, a 1 bit (CCITT, JBIG2), JPEG 2000 e le maschere di trasparenza. Font e metadati non si toccano.
- La risoluzione si calcola sulla dimensione con cui l'immagine appare nella pagina; se appare più volte, vale la più grande.
- Se il risultato non è più piccolo dell'originale, non crea il file e lo dice.

## App per Mac

Da macOS 14, Apple Silicon e Intel, come Lanterna. Swift + AppKit.

```
+--------------------------------------------------+
|  Cerca uno strumento...                          |
|  Unisci   Dividi   Organizza  Estrai   Ruota     |
|  Comprimi Immagini PDF->img   Proteggi Ripara    |
|        Trascina qui i file per iniziare          |
+--------------------------------------------------+
            | si sceglie uno strumento
+--------------------------------+-----------------+
|  [pag 1] [pag 2] [pag 3]       |  Comprimi       |
|  [pag 4] [pag 5] ...           |  Livello: ( v ) |
|  + aggiungi file               |  Salva in: ...  |
|                                |  [ Comprimi ]   |
+--------------------------------+-----------------+
```

- Trascinando prima i file, compaiono solo gli strumenti che li accettano.
- Le anteprime si creano solo per le pagine visibili.
- Durante un lavoro: avanzamento e Annulla. Alla fine: apri, mostra nel Finder, e per Comprimi la dimensione prima e dopo.
- Tastiera e VoiceOver funzionano in ogni schermata, griglia compresa.
- L'aspetto grafico lo sceglie chi costruisce, per autorizzazione di Francesco (2026-12-27), e si mostra a lui con schermate dell'app vera.
- Distribuzione: `.dmg` nelle Releases di GitHub. Senza notarizzazione Apple, al primo avvio serve "Apri comunque", come per Lanterna.

## Riga di comando

Stessi strumenti e stesse opzioni, ricavati dal catalogo: `<nome> compress --level strong *.pdf`. Comandi in inglese, uscita leggibile o `--json`, codice d'uscita diverso da zero se almeno un file fallisce. Le password si leggono dal terminale o da stdin, non dagli argomenti.

## Velocità

Obiettivi iniziali su un M4 Pro **[proposta]**, da confermare con le prime misure: oggi non è ancora misurato nulla. Guidano le scelte (per esempio ricomprimere le immagini in parallelo), ma non bloccano un rilascio.

| Azione | Obiettivo |
|---|---|
| avvio fino alla finestra utilizzabile | meno di 300 ms |
| prima pagina visibile di un PDF di 100 pagine | meno di 200 ms |
| unire 10 PDF, 100 MB in totale | meno di 1 s |
| comprimere 100 pagine scansionate a 300 dpi, livello Consigliata | meno di 5 s |

Un comando di misura ripete queste prove su una raccolta fissa e segnala i peggioramenti.

## Verifica

- **Raccolta di PDF** pubblici: normali, enormi, corrotti, con moduli, firmati, cifrati, con testo da destra a sinistra. Uno script li scarica; non stanno nel repo.
- **Per ogni strumento:** il risultato supera il controllo di qpdf, ha il numero di pagine atteso e, dove il contenuto non deve cambiare, le pagine disegnate sono uguali a prima.
- **File corrotti:** nessun PDF della raccolta può far cadere app o riga di comando.
- **CI su tutti e tre i sistemi** per core e riga di comando fin dalla fase 1, così Windows e Linux non riservano sorprese.

## Fasi

1. Core, riga di comando, app Mac con le funzioni base (questo documento).
2. Windows (Win32 in Rust) e Linux (GTK4), stesse funzioni.
3. **Editor** e modifica.
4. OCR, confronto, PDF/A, firma con certificato, web → PDF.
5. Operazioni in catena, cartelle sorvegliate, menu del tasto destro.

Ogni fase ha un proprio documento.

### Editor (fase 3) [deciso: come iLovePDF]
- **Testo:** aggiungerne di nuovo; modificare, spostare ed eliminare quello già presente.
- **Immagini:** aggiungere, spostare, ridimensionare, ruotare; sostituire o eliminare quelle già presenti.
- **Resto:** forme, evidenziazioni, commenti, disegno a mano, ordine avanti/dietro; poi filigrana, numeri di pagina, ritaglio, moduli, firma disegnata e censura che elimina davvero il contenuto.
- **Limite noto:** molti PDF contengono solo i caratteri usati. Scrivendo una lettera che manca serve un font simile, e l'app deve dirlo. Il testo inoltre non rifluisce come in Word.
- **Cosa prepara la fase 1:** "Organizza" usa già un documento aperto con elenco di modifiche, annulla/ripeti e salvataggio finale. L'editor aggiunge nuovi tipi di modifica allo stesso modello.
- **Prova tecnica, fatta il 2026-12-27** su 30 PDF pubblici (`docs/text-editing-findings.md`): PDFium va bene per disegnare e per trovare il testo sotto il cursore, non per scrivere le modifiche, perché salvando rovina colori e spaziature di altre parti della pagina e non segnala le lettere mancanti. L'editor userà quindi un nostro editor del contenuto delle pagine sopra gli oggetti di qpdf.

### OCR (fase 4)
Misure del 2026-12-27 su M4 Pro: 3 pagine A4 in italiano generate al computer, in tre versioni (pulita, scansione storta e rumorosa, finta foto con ombre). Tempo per pagina e caratteri sbagliati:

| Motore | Pulita | Scansione | Foto |
|---|---|---|---|
| Apple Vision, accurato | 0,16 s / 0,11% | 0,16 s / 0,11% | 0,15 s / 0,12% |
| PP-OCRv5 mobile latin, 8 thread | 0,48 s / 0,14% | 0,43 s / 0,13% | 0,51 s / 0,18% |
| PP-OCRv6 small, 8 thread | 0,63 s / 0,13% | 0,60 s / 0,07% | 0,71 s / 0,21% |
| PP-OCRv6 tiny, 8 thread | 0,26 s / 0,20% | 0,22 s / 0,46% | 0,32 s / 1,07% |
| Tesseract fast, 1 thread | 0,78 s / 0,15% | 0,86 s / 0,13% | 0,52 s / 41,31% |

A parità di un thread, PP-OCRv5 richiede circa 2,1 s e Tesseract meno di 1 s.

**Scelta [proposta]:** Apple Vision su Mac; PP-OCR (modelli Apache-2.0, eseguiti con ONNX Runtime) su Windows e Linux. Niente Tesseract.

Limiti della prova: poche pagine, artificiali, a una colonna, senza pre-elaborazione delle foto (che aiuterebbe Tesseract). Prima della fase 4 va ripetuta su scansioni vere, colonne e tabelle, e su un PC Windows, dove va provato anche l'OCR integrato.

## Nome

Da scegliere prima del primo rilascio pubblico. Fino ad allora si usa `pdfapp`, definito in un solo punto per cambiarlo facilmente.

## Lasciato a chi costruisce

Protocollo tra core e processi di lavoro, divisione in crate, versioni delle librerie, come compilare qpdf e PDFium per ogni sistema, formato delle impostazioni.
