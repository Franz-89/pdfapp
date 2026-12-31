# Editor delle pagine: progetto della fase 3

Completa il [progetto generale](2026-12-27-pdf-app-design.md) e quello delle [app per Windows e Linux](2026-12-28-windows-linux-design.md), che restano validi. Le scelte segnate **[mia]** sono di chi costruisce; quelle segnate **[Francesco]** sono state decise da Francesco. Francesco ha approvato il progetto il 2026-12-30, con la compilazione dei moduli rimandata a dopo.

## Scopo

Aprire un PDF e modificarlo come si fa con iLovePDF, ma sul proprio computer, senza inviare il file a nessuno e senza aspettare. **[Francesco]**

**Riuscita:** una persona apre un contratto, ci scrive nome e data, aggiunge il logo, evidenzia una riga, firma con il mouse e salva. Il risultato si vede uguale in ogni altro programma, il resto della pagina non è cambiato e l'originale è intatto.

**Fallimento, anche se tutto il resto funziona:**
- ciò che si vede mentre si modifica è diverso da ciò che si salva;
- una modifica altera un'altra parte della pagina;
- la pagina scatta quando si sposta un oggetto o si ingrandisce.

## Cosa c'è, e in che ordine

L'editor esce in due parti, ognuna completa e utilizzabile. **[Francesco: prima ciò che si aggiunge]**

### Prima parte: aggiungere

| Oggetto | Come |
|---|---|
| **Testo** | un clic sulla pagina e si scrive; font, dimensione, grassetto, corsivo, colore, allineamento; va a capo nella larghezza della casella |
| **Immagine** | JPG e PNG, su Mac anche HEIC; dalla finestra dei file, trascinata o incollata |
| **Evidenziazione** | si trascina sulle parole e segue le righe; dove non c'è testo, come in una scansione, è un rettangolo |
| **Forme** | rettangolo, ellisse, linea, freccia; colore e spessore del bordo, riempimento, trasparenza |
| **Disegno a mano** | colore e spessore |
| **Firma** | disegnata con mouse, touchpad o penna, oppure da un'immagine; si può riusare |

Su ogni oggetto aggiunto: selezionare, spostare, ridimensionare, ruotare, duplicare, eliminare, portare avanti o dietro rispetto agli altri oggetti aggiunti. Selezione multipla. Annulla e ripeti per tutto. Copia e incolla tra le pagine.

### Seconda parte: ciò che c'è già

- **Testo:** un clic su una riga e si corregge; spostare, eliminare, cambiare dimensione e colore.
- **Immagini:** spostare, ridimensionare, sostituire, eliminare.

### Dopo, con un progetto proprio

Compilare i campi dei moduli, filigrana, numeri di pagina, ritaglio, censura, commenti. **[mia]**

### Esclusi

- Paragrafi che si riscrivono da soli andando a capo, come in Word.
- Firma digitale con certificato (fase 4): la firma di questa fase è un disegno e non ha il valore di un certificato. L'app lo dice dove si crea.
- Riscrivere testo da destra a sinistra, verticale, cinese, giapponese e coreano, o il testo invisibile delle scansioni. I primi si possono spostare ed eliminare; il testo invisibile non si tocca, perché la parola che si vede è nell'immagine e resterebbe lì. L'app lo dice al clic.
- Aggiungere testo in quelle scritture, ed emoji: i font inclusi non le hanno. L'app lo dice mentre si scrive e non salva quadratini al posto delle lettere.

## Come si usa

"Modifica" è uno strumento come gli altri, in cima all'elenco, e lavora su un documento alla volta.

```
 ← Strumenti   Seleziona  Testo  Immagine  Evidenzia  Forme  Disegna  Firma   ↶ ↷   Salva
┌─────┬───────────────────────────────────────────────┬──────────────┐
│ p1  │                                               │ Font         │
│ p2  │      pagina intera, con zoom                  │ Dimensione   │
│ p3  │                                               │ Colore       │
│     │                                   − 100% +    │ Elimina      │
└─────┴───────────────────────────────────────────────┴──────────────┘
```

- A sinistra le pagine in piccolo, al centro la pagina, a destra le proprietà di ciò che è selezionato. Pulsanti, menu e scorciatoie sono quelli di ogni sistema.
- Le pagine a sinistra servono per muoversi nel documento. Per riordinarle, ruotarle o toglierle c'è Organizza. **[mia]** Gli oggetti sono legati all'identità della pagina e non al suo numero, così le due cose si potranno unire.
- Le pagine scorrono una sotto l'altra. Zoom dal 25% all'800%, adattamento alla larghezza e alla pagina, gesto del touchpad e Ctrl/Cmd con la rotella.
- Dopo aver messo un oggetto si torna a "Seleziona"; "Evidenzia" e "Disegna" restano attivi finché non si cambia. **[mia]**
- Spostando un oggetto, delle guide lo allineano ai bordi, al centro della pagina e agli altri oggetti. Un tasto le sospende.
- **Salva** crea un file nuovo accanto all'originale, `nome-modificato.pdf`, con le regole di sempre (nessuna sovrascrittura, cartella a scelta). Dopo il salvataggio si può continuare a modificare: un secondo Salva crea un altro file.
- **Campi da compilare e annotazioni già presenti** stanno sempre sopra ciò che si aggiunge: è così che ogni programma mostra un PDF. L'app li disegna sopra anche mentre si modifica, e avvisa quando un oggetto ne finisce sotto. **[mia]**
- Chiudendo con modifiche non salvate, l'app lo chiede.
- Un file firmato digitalmente: l'app avvisa prima di iniziare che la firma non sarà più valida. Un file con password resta protetto con le regole degli altri strumenti; se i permessi vietano le modifiche vale ciò che già fanno gli altri strumenti.

**Una volta salvato, ciò che si è aggiunto fa parte della pagina.** Gli altri programmi non lo vedono come un'annotazione da togliere con un clic. Riaprendo il file, testo e immagini si modificano con la seconda parte dell'editor; forme, disegni, evidenziazioni e firme no. **[mia]** L'alternativa, annotazioni standard, le renderebbe modificabili ovunque, anche da chi riceve il documento, e ogni programma le mostra a modo suo.

**La firma** si ricorda solo se la persona lo chiede. Resta nella cartella delle impostazioni dell'utente, leggibile solo da lui, e si cancella con un pulsante. Non è cifrata: l'app lo dice. **[mia]**

**Tastiera e lettori di schermo:** ogni oggetto aggiunto ha un nome ("Testo: Mario Rossi, pagina 1"), si raggiunge con Tab, si sposta con le frecce (1 punto, 10 con Maiusc) e si ridimensiona con una combinazione. Il testo si può aggiungere al centro della pagina senza mouse. Fa parte di ogni passo, non si aggiunge alla fine.

## Approcci considerati

### Ordine del lavoro

| Come | Pro | Contro |
|---|---|---|
| **A. Prima aggiungere [scelto da Francesco il 2026-12-30]** | qualcosa di utile presto, su basi sicure | il testo già presente arriva dopo |
| B. Prima il testo già presente | affronta subito la parte difficile | per molto tempo niente da usare |
| C. Tutto insieme | un solo rilascio | difetti scoperti tardi |

Prima di scegliere la base è stata fatta una prova usa e getta sul testo già presente ([risultati](../../text-rewriting-findings.md), in inglese): 371 righe di 75 PDF. Eliminare è riuscito 367 volte su 371, spostare 367 su 371 (348 lasciando il testo al suo posto nel contenuto), riscrivere tra 297 e 305 su 309. Per il testo la seconda parte si può quindi costruire, e detta la forma del modello qui sotto. Non sono state provate le immagini già presenti, né il cambio di dimensione e colore del testo.

### Come mostrare gli oggetti mentre si modificano

| Come | Pro | Contro |
|---|---|---|
| **Un solo calcolo condiviso produce tracciati e immagini; ogni app li disegna e il motore scrive gli stessi nel PDF [scelto, mia]** | ciò che si vede è ciò che si salva, uguale sulle tre app | c'è una parte nuova da scrivere e provare bene |
| Ogni app disegna con gli strumenti del suo sistema | parte subito | righe che vanno a capo in punti diversi tra schermo e file, e tra un sistema e l'altro |
| Il motore ridisegna la pagina a ogni modifica | nessun disegno nelle app | troppo lento per seguire il mouse |

## Architettura

```
app Mac        app Windows       app Linux        riga di comando
   |                |                |                  |
   +------- pdfapp-desk: editor, selezione, annulla     |
                    |                                   |
            pdfapp-page (nuovo): oggetti, misure, testo |
                    |                                   |
               pdfapp-core -----------------------------+
                    |
        pdfapp-worker: disegna una zona, scrive le modifiche
```

### Prima di tutto: l'app Mac sulla logica condivisa

Oggi circa 2.300 righe di Swift ripetono ciò che fa `pdfapp-desk`. Con l'editor le regole si allontanerebbero. L'app Mac passa a `pdfapp-desk` **senza cambiare per chi la usa**: stesse schermate, stessi testi, stessi tempi di avvio. **[mia]**

- `Desk` vive sul thread dell'interfaccia; il ponte UniFFI lo rispetta e gli avvisi dagli altri thread passano di lì.
- Le foto HEIC restano una capacità del Mac: `pdfapp-desk` accetta un convertitore fornito dall'app, per lettura, anteprima e lavoro.
- I test attuali dell'app Mac si portano, non si buttano: sono la prova che il comportamento è lo stesso.
- Le differenze trovate tra Swift e Rust si decidono una per una, e si scrivono.

### `pdfapp-page`: gli oggetti e le misure

Crate Rust senza interfaccia e senza motori PDF. Contiene:

- **gli oggetti:** identificativo stabile, pagina, posizione, rotazione, contenuto. L'ordine nell'elenco è l'ordine avanti/dietro;
- **le misure:** punti PDF sulla pagina come si vede (rotazione e ritaglio della pagina già applicati). La conversione avviene in un solo punto, nel motore;
- **il testo:** scelta delle lettere, larghezze, a capo, allineamento, con gli stessi font che finiscono nel PDF;
- **il disegno:** ogni oggetto diventa un elenco di tracciati e immagini. Le app lo mostrano, il motore lo scrive;
- **il puntatore:** che cosa c'è sotto, maniglie, guide di allineamento.

**Le modifiche sono un elenco applicato all'originale,** che non cambia mai mentre si lavora. Salvare parte sempre dall'originale, mai dal risultato di prima. Nella prova, più modifiche in una volta e una alla volta hanno dato gli stessi pixel su 48 pagine su 48. Il modello prevede da subito modifiche che puntano a un pezzo di contenuto originale (percorso, operatore, lettere), usate dalla seconda parte.

Annulla e ripeti usano la cronologia già presente in `pdfapp-desk`. Un trascinamento o una parola scritta contano come un passo solo.

### Scrivere il testo

Mentre si scrive, testo e cursore li disegna l'app con il calcolo di `pdfapp-page`, su tutti e tre i sistemi. Il sistema serve solo a ricevere ciò che si digita (accenti, tastiere di altre lingue, emoji) e a informare i lettori di schermo. **[mia, dopo una prova: [risultati](../../typing-on-the-page-findings.md), in inglese]**

- Un campo del sistema sopra la pagina andava a capo in punti diversi: 36 larghezze su 340 su Mac, 60 su 340 in Linux, 118 su 170 in Windows. Confermando, il testo sarebbe saltato. Mostrava anche lettere che i font inclusi non hanno, come se si potessero salvare.
- Le regole di scrittura (cursore, selezione, movimento per parole, annulla) stanno in Rust, una volta sola.
- Mentre si compone una parola in una scrittura che i font non hanno, per esempio il giapponese, la si vede con un font del sistema; confermando, l'app dice che cosa manca.

### Disegnare la pagina

- Una nuova richiesta al processo di lavoro: disegna *questa zona* della pagina a *questa scala*, con il contenuto e i campi e le annotazioni come due immagini separate. Gli oggetti aggiunti stanno in mezzo. Oggi esiste solo la pagina intera, fino a 1.536 punti nelle app.
- Ingrandendo si vede subito l'immagine che c'è già, allargata, poi quella nitida. Le zone fuori vista si lasciano andare entro un limite di memoria.
- Gli oggetti aggiunti si disegnano sopra, nell'app: spostarli non richiede il motore.
- Serve anche la posizione del testo nella pagina, per far seguire le righe all'evidenziazione. La dà PDFium, che nella prova va bene per leggere.

### Scrivere nel PDF

- Mai con PDFium: salvando rovina altre parti della pagina ([prova del 2026-12-27](../../text-editing-findings.md)). Scrive codice nostro sopra qpdf.
- Il contenuto originale resta byte per byte; si racchiude in modo che il suo stato non influenzi ciò che si aggiunge dopo. Risorse condivise tra pagine si copiano prima di aggiungere.
- **Testo vero:** si seleziona, si cerca e si copia. Nel file entrano solo le lettere usate.
- **Immagini:** i JPG entrano senza ricompressione, come in Immagini → PDF. La stessa immagine usata più volte entra una volta sola.
- **Evidenziazioni** in modalità "moltiplica", così il testo sotto resta nero.
- PDF con tag di accessibilità: ciò che si aggiunge non viene descritto. L'app lo dice con un avviso nuovo; i tag che ci sono restano.

### Font

Nell'app entrano tre famiglie libere, **Liberation Sans, Serif e Mono**, ognuna in quattro stili. Hanno le stesse larghezze di Arial, Times New Roman e Courier New e coprono latino, greco e cirillico. **[mia]**

- Licenza **OFL 1.1**, seconda eccezione alle licenze del progetto dopo quella di UniFFI: si possono includere e distribuire gratis, anche dentro i PDF. Non è 0BSD: vale solo per i file dei font, che non modifichiamo, e non pone condizioni sul nostro codice né sui PDF creati. Va aggiunta alle licenze ammesse e ai pacchetti.
- I font installati sul computer restano fuori: molti non permettono di essere inclusi in un PDF, e lo stesso documento non si potrebbe modificare allo stesso modo su un altro computer. Si potranno aggiungere più avanti, solo quelli che lo permettono.

### Seconda parte: il testo già presente

Regole che vengono dalla prova:

- Si riscrivono solo i punti toccati; il resto del contenuto resta com'è.
- **Prima una prova breve** su ciò che non è stato provato: immagini già presenti, dimensione e colore del testo. Se una parte riesce male, il testo esce comunque e quella parte si decide con Francesco. **[mia]**
- Le righe si riconoscono all'apertura e non si ricalcolano durante il lavoro. Sbagliate circa 4 su 100.
- **Lettere mancanti:** si aggiungono solo quelle con un font simile, e l'app lo mostra mentre si scrive.
- **Testo più lungo:** se finisce sopra qualcos'altro o viene tagliato, l'app lo segnala; non sposta il resto.
- **Spostare:** il testo resta al suo posto nel contenuto. Se lì verrebbe tagliato, si riscrive in fondo alla pagina: si vede intero, ma sopra tutto il resto e senza il suo tag di accessibilità o livello.
- Un collegamento segue il testo se copre solo quella riga; una sottolineatura disegnata a parte resta dov'è.
- Il testo eliminato sparisce dal contenuto della pagina, comprese le descrizioni nascoste che contiene. Può restare altrove (segnalibri, descrizioni della struttura, metadati): non è uno strumento di censura, che verrà a parte.
- Dove riscrivere non si può, l'app lo dice al clic e offre di spostare o eliminare.

### Seconda parte: come motore e app si parlano

Due prove brevi hanno chiuso i dubbi rimasti ([immagini](../../image-rewriting-findings.md), [dimensione e colore](../../text-style-findings.md), in inglese). Sui PDF della raccolta le immagini riescono 75 volte su 75 in ogni operazione, il colore 364 su 368, la dimensione 367 su 368.

**Pezzi.** Il motore legge la pagina originale una volta e ne dà i pezzi: righe di testo e immagini, dal fondo alla cima. Un pezzo ha un identificativo (pagina e posto nell'ordine di lettura), il contorno, che cosa se ne può fare e, se qualcosa non si può, il motivo. L'originale non cambia mentre si lavora, quindi i pezzi non si ricalcolano.

**Una modifica per pezzo.** L'elenco delle modifiche tiene, accanto agli oggetti aggiunti, al massimo una voce per pezzo con il suo stato finale: eliminato, spostato, testo nuovo, dimensione, colore, immagine nuova. Si applica sempre all'originale. Nella prova l'ordine non contava, mentre salvare e rileggere a ogni passaggio perdeva la riga 47 volte su 441. La voce porta anche il testo o la misura che il pezzo aveva: se non corrispondono, il motore si ferma invece di toccare un'altra cosa.

**Ciò che si vede è ciò che si salva, anche qui.**

- **A riposo** la pagina è disegnata dal motore con le modifiche già applicate, dallo stesso codice che salva.
- **Mentre si trascina o si scrive** l'app mostra la pagina senza il pezzo e, sopra, il pezzo disegnato da lei: per una riga i contorni delle lettere del font del PDF, che il motore dà al clic con le larghezze; per un'immagine o un font senza contorni, una figura trasparente.
- Quando la mano si ferma, il disegno del motore prende il posto di quello provvisorio, come già succede per lo zoom.

**Scelte sul testo [mie]**

- Una riga che esce dalla pagina o copre la vicina si può fare: l'app avvisa. Bloccarla toglierebbe una libertà e gli avvisi sbagliano: con il testo al 125%, 26 falsi allarmi e 9 casi non visti su 368.
- Una riga con più colori ne riceve uno solo, per intero. Lo stesso vale per la dimensione, che cambia in proporzione.
- Il grassetto e il corsivo del testo già presente non si offrono: il file ha il font giusto solo per una riga su sette.
- Il testo usato come ritaglio non si tocca: togliendolo si scoprirebbe ciò che ritagliava.
- Il colore non si cambia al testo invisibile e alle lettere che hanno colori propri. Con trasparenze o fusioni l'app avvisa che verrà diverso.

**Scelte sulle immagini [mie]**

- L'immagine nuova si vede intera, nel posto della vecchia e con le sue proporzioni. Se la vecchia era ritagliata (per esempio in tondo), la nuova riempie il ritaglio e può perdere i bordi.
- La nuova è sempre dritta: dalla vecchia non si riprende niente, tranne il livello a cui appartiene. In 12 casi su 75 riprendere anche il resto la capovolgeva.
- La vecchia descrizione per i lettori di schermo si toglie quando l'immagine cambia: descriverebbe un'altra figura.
- Scansioni e sfondi grandi come la pagina si prendono solo con un secondo gesto voluto.
- I pezzetti di un disegno non si offrono uno per uno. Prenderli come un disegno solo è da provare.
- L'ordine delle vie quando un ritaglio taglia l'immagine spostata: sul posto, fuori dal ritaglio, ritaglio allargato su una copia, e solo per ultimo in fondo alla pagina. Quest'ultima mai da un gruppo con trasparenza, fusione o maschera.
- Un'immagine usata altrove cambia solo dove si è chiesto. Se non la usa più nessuno, esce dal file.
- Un'ombra o una scritta disegnate a parte restano dove sono.

### Riga di comando

`pdfapp edit documento.pdf --edits modifiche.json`: l'elenco delle modifiche in un file JSON documentato, con le immagini indicate per percorso. Serve agli script e alle prove automatiche. **[mia]** Il formato può cambiare finché non c'è una versione pubblica.

## Velocità

Obiettivi iniziali sul M4 Pro **[proposta]**, da confermare con le prime misure:

| Cosa | Obiettivo |
|---|---|
| aprire "Modifica" su un PDF di 100 pagine già letto | pagina visibile in 0,2 s |
| spostare o ridimensionare un oggetto | nessun fotogramma oltre 33 ms |
| ingrandire | risposta immediata, immagine nitida in 0,2 s |
| salvare 100 pagine con 20 oggetti | meno di 1 s |
| avvio dell'app | non peggiora |

In Linux senza scheda grafica, a tutto schermo su un 4K al 200%, già oggi un fotogramma richiede circa 100 ms: è un'eccezione nota, da migliorare se si può.

## Errori e casi difficili

- Il file cambia sul disco mentre si modifica: le modifiche non si salvano su un documento diverso; l'app lo dice (errore già esistente).
- Una pagina non si disegna: si vede un segnaposto, le altre si modificano.
- Il processo di lavoro cade: le modifiche sono nell'app e non si perdono.
- L'app stessa cade: le modifiche non salvate si perdono. Il recupero automatico non è in questa fase. **[mia]**
- Pagine ruotate, ritagliate, con unità di misura diverse, enormi o minuscole.
- Oggetto spostato in parte fuori dalla pagina: consentito; del tutto fuori: resta un bordo da afferrare.
- Immagine enorme: si mostra ridotta, si salva intera.

## Verifica

- **Confronto dei pixel:** ciò che l'app mostra e ciò che si rilegge dal PDF salvato devono coincidere, per ogni tipo di oggetto e nelle tre app, salvo l'ammorbidimento dei bordi, che ogni sistema calcola a modo suo. La tolleranza si fissa una volta e non si allarga per far passare una prova. Compresi gli oggetti che finiscono sotto un campo o un'annotazione.
- **Il resto della pagina non cambia:** su tutta la raccolta di PDF, nessun pixel diverso fuori dagli oggetti, con PDFium e con un secondo programma. Unica eccezione nella seconda parte: PDFium arrotonda le larghezze di alcuni font, soprattutto di LaTeX, e il testo dopo la correzione può apparire spostato fino a 0,44 punti; gli altri programmi lo mostrano giusto.
- **Testo:** si rilegge uguale a come è stato scritto; le lettere si controllano disegnandole, perché la sola estrazione ha già ingannato.
- Regole di oggetti, testo, selezione e annullamento provate senza schermo sui tre sistemi; le app usate davvero, con mouse e tastiera, come nella fase 2.
- Ogni PR ha una revisione indipendente. Su Windows le prove si ripetono su x64 e ARM.
- **Resta da provare a mano:** penna e tocco, un PC Windows vero, lettori di schermo ascoltati da una persona, il risultato in Acrobat.

## Ordine

1. App Mac su `pdfapp-desk`.
2. `pdfapp-page`, disegno di una zona, scrittura nel PDF, `pdfapp edit`: provabili senza interfaccia.
3. Prova breve in ogni app del punto più incerto: scrivere testo sulla pagina con accenti, tastiere di altre lingue e lettori di schermo.
4. Pagina grande con zoom nelle tre app.
5. Oggetti, uno alla volta, nelle tre app insieme: testo, immagine, forme, disegno, evidenziazione, firma.
6. Pacchetti di prova con la prima parte completa.
7. Prova breve, poi testo e immagini già presenti.
8. Chiusura: misure, documenti, prove finali.

Dopo il punto 6 Francesco prova la prima parte prima che si vada avanti con la seconda.

## Lasciato a chi costruisce

Librerie per font e forme delle lettere, purché con licenza ammessa (candidati: `skrifa`, `harfrust`, `subsetter`); formato del JSON; come il ponte UniFFI espone `pdfapp-desk`; tasti esatti; aspetto delle maniglie; come dividere i passi in PR.

## Com'è andata, prima parte

Solo ciò che, costruendo, è risultato diverso da quanto scritto sopra.

- **Un'app alla volta, non un oggetto alla volta nelle tre app.** Le regole dell'editor sono state scritte prima, tutte, in `pdfapp-desk`. Poi ogni app ha avuto tre passi: pagina grande e forme; testo e immagini; disegno, evidenziazione e firma.
- **Il file che cambia sul disco** non ferma il lavoro. L'app lo dice e chiede quando passare al documento nuovo, con gli oggetti dov'erano; quelli su una pagina che non c'è più si possono riportare. Se il file era solo sparito per un momento, come in una cartella sincronizzata, si va avanti da soli.
- **Una pagina che non finisce mai di disegnarsi** teneva ferme le altre. Dopo 5 secondi lascia il posto, e i processi che guardano le pagine sono sempre due.
- **L'evidenziazione** può partire prima che si sappia dove sono le parole: le segue appena arrivano.
- **Righe a mano e testi lunghissimi** rallentavano a ogni punto e a ogni lettera. Ora l'editor dice che cosa è nuovo, e le app ridisegnano solo quello.
- **Le linee più sottili di un pixel** si vedono spesse un pixel, come le mostra il motore.
- **Dopo aver scritto, il programma rilegge la pagina** come farebbe un lettore. Su una pagina rotta in un modo che nasconderebbe ciò che si aggiunge non crea il file, e dice quale pagina è; se non è sicuro del posto, avvisa.
- **Immagini:** da una foto si tolgono le note private (luogo, data, apparecchio). Un PNG compresso male, come quelli che un'app scrive in fretta quando si incolla, si ricomprime senza perdita.
- **I font** nei pacchetti del Mac stanno una volta sola in una cartella: dentro ogni programma, per due processori, erano quattro copie. Se uno manca o è cambiato l'editor non si apre, e l'app lo dice.
- **Linux: alla fine della sessione,** se nessuno risponde, le modifiche si salvano in un file nuovo accanto all'originale. Il resto del recupero automatico resta escluso.
- **Il confronto dei pixel** nella prima versione confrontava il disegno dell'app con se stesso, o perdonava troppo. Ora la finestra si confronta con il file salvato disegnato dal solo motore, e ogni app è stata guastata apposta per vedere se il confronto se ne accorge.
- **Due obiettivi non sono raggiunti sempre** (le misure sono in [bench.md](../../bench.md)). In Linux senza scheda grafica, su un 4K al 200% a tutto schermo, dopo uno zoom la pagina è nitida in 0,3–0,4 s invece di 0,2. In Windows e Linux, in un testo di 100.000 lettere, qualche lettera richiede più di 33 ms.

## Com'è andata, seconda parte

- **Ogni modifica è giudicata prima di salvare.** Il progetto si fidava delle regole di scrittura; le revisioni hanno trovato sempre un altro modo di nascondere o perdere una lettera. Ora il motore rilegge la pagina cambiata e ne guarda l'inchiostro con PDFium, e rifiuta ciò che non torna.
- **La pagina con le modifiche la fa il codice che salva,** presa da sola e tenuta in memoria, con il file chiuso subito (altrimenti su Windows nessuno potrebbe sostituirlo). Così ciò che si vede è ciò che si salva, collegamenti ed evidenziazioni compresi, che seguono la loro riga.
- **Una riga può cambiare mentre il motore ne dà ancora le lettere:** ciò che si scrive e il salvataggio chiesto in quel momento aspettano, invece di andare persi.
- **Disegni fatti di pezzetti:** provati, non si offrono come un oggetto solo. Si lasciano fuori le sfumature; le strisce si uniscono solo quando non possono essere altro, e due foto che si toccano restano due.
- **Eliminare toglie il testo anche dai tag di accessibilità e dalle copie dei moduli;** segnalibri, titolo, note e allegati non si toccano, e l'app non promette una cancellazione sicura.
- **Un'immagine grande quanto la pagina si prende con due clic.**
- **Riga di comando:** `pdfapp edit` accetta le modifiche; il comando che elenca i pezzi di una pagina non è stato fatto.
- **Foto HEIC su Windows:** lasciate cadere.

