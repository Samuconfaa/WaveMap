# Prompt log

## Scopo

Questo file raccoglie i prompt realmente significativi usati durante il progetto. Non deve contenere
tutto, ma solo gli scambi che hanno influenzato decisioni, codice, struttura o test.

---

## Prompt 01

### Data
2026-11-15

### Strumento
- Claude (Project "Agent's Docs Generator")

### Obiettivo
Trasformare la descrizione iniziale di WaveMap RF in documentazione completa e pianificazione per iterazioni.

### Prompt
```text
PROJECT CONTEXT: WaveMap RF - applicazione desktop in Rust per modellare la pianta di casa/ufficio,
posizionare router Wi-Fi ed eseguire una simulazione di propagazione con ray tracing 2D.
Goals, users, feature F1-F6, requisiti non funzionali, vincoli tecnici (Rust stable, egui/eframe,
JSON con schema version, nessuna rete a runtime), edge case e assunzioni.
Istruzione finale: usare questo prompt nel Project Generation System per generare la documentazione completa.
```

### Output utile
Analisi del brief: ambiguità sul modello fisico (ordine di riflessione, diffrazione, modello di
attenuazione), sulla gestione di più router e più piani, sulla banda 6 GHz, sulla tabella di throughput,
sulla calibrazione e sullo stack. Elenco di 19 domande tecniche e proposta di default.

### Decisione presa
Accettato integralmente: le domande sono state fatte una alla volta con scelte cliccabili.

### Motivazione
Il brief è dettagliato ma lascia aperte scelte che cambiano architettura e numero di iterazioni; chiarirle prima evita rilavorazioni.

---

## Prompt 02

### Data
2026-11-15

### Strumento
- Claude (Project "Agent's Docs Generator")

### Obiettivo
Chiarire i requisiti tecnici con domande a scelta singola.

### Prompt
```text
Le domande devi farmele in chat cliccabili una alla volta.
```
Risposte scelte dall'utente (raccomandazioni accettate salvo dove indicato):
riflessioni max 2; **diffrazione UTD completa con diffrazione multipla**; **attenuazione dB/cm con spessore**;
**porta con stato aperta/chiusa**; angoli liberi con snap opzionale; tra piani termine additivo per solaio;
miglior server; 6 GHz fuori scope; **canali larghi 40/160 MHz con stream = antenne del router**;
Nelder-Mead proprio; min 10 misure/banda + regolarizzazione + 20% validazione; UI IT+EN; sfondo pianta fuori scope;
elenco crate confermato; riferimento 4 core / 8 GB / 150 m² per piano su 2 piani; CI su 3 OS + zip/tar; MIT OR Apache-2.0.

### Output utile
Insieme di decisioni vincolanti riportate in `spec.md` (tabella "Decisioni confermate") e in `architecture.md`.

### Decisione presa
Accettato con modifiche dove l'utente ha scelto un'alternativa alla raccomandazione.

### Motivazione
Le scelte dell'utente che si discostano dal default comportano rischi mitigati nel piano:
- UTD completa con diffrazione multipla → rischio di superare 60 s; mitigato con accelerazione spaziale, tetto ai raggi e **scala di degradazione automatica** (it-09).
- dB/cm con spessore → più parametri da calibrare; mitigato con parametri "identificabili" e regolarizzazione (it-11).
- Porta aperta/chiusa → gli stipiti diventano spigoli di diffrazione; test E13.
- Canali larghi e stream = antenne → stima ottimistica; mitigato con regole di coerenza (larghezza e stream limitati dallo standard, soglia scalata con la larghezza) ed etichetta "massimo teorico".

---

## Prompt 03

### Data
2026-11-15

### Strumento
- Claude (Project "Agent's Docs Generator")

### Obiettivo
Generare in un'unica operazione tutti i file del progetto adattando i template (originariamente per .NET MAUI) a Rust/egui.

### Prompt
```text
(Consolidamento automatico dopo le risposte: generare .gitignore, CLAUDE.md, README.md, docs/*.md e iterazioni.)
```

### Output utile
Struttura del workspace, 13 iterazioni, matrice di test con valori analitici, scala di degradazione, adattamenti dei template.

### Decisione presa
Accettato; due adattamenti segnalati:
- `api-notes.md` descrive i **formati dati locali** invece di API esterne (non ce ne sono).
- Aggiunta della crate `directories` (non nell'elenco iniziale) per la cartella di configurazione: da confermare in it-03.

### Motivazione
Mantenere la struttura dei template senza inventare API inesistenti; la crate aggiuntiva evita percorsi hardcoded non portabili.

---

## Prompt 02 (it-01)

### Data
2026-11-15

### Strumento
- Claude Code

### Obiettivo
Eseguire l'iterazione 01 (workspace, finestra eframe, i18n, CI, licenze, skill) e verificare la disponibilità del nome.

### Prompt
```text
procedi con l'iterazione 1
```

### Output utile
Workspace compilante, finestra vuota "WaveMap RF", CI su 3 OS, tre skill in `.claude/skills/`.

### Verifica del nome (task 11, eseguita 2026-11-15)
- crates.io: `wavemap-rf` e `wavemap` non esistono (HTTP 404, nessun risultato di `cargo search`).
- GitHub (ricerca `wavemap` nel nome): 48 repository, tra cui `ethz-asl/wavemap` (mappatura 3D per robotica). Nessuna corrispondenza esatta di "WaveMap RF", ma il nome base è **affollato**: rischio di confusione, non di conflitto su crates.io.
- Decisione: mantenere "WaveMap RF" come nome provvisorio e il nome crate `wavemap-rf` se si pubblica; rivalutare in it-13.

### Motivazione
Chiude R6 per quanto riguarda crates.io; lascia aperto solo il rischio di confusione di marchio/ricerca.

---

## Prompt 03 (it-02)

```text
procedi con la it 2
```

### Output utile
Modello di dominio, tabelle, `SimSettings`, geometria 2D, rilevamento stanze, validazione con `Issue` (tipo, severità, posizione, chiave i18n), pianta `apartment_2br` come fixture, test T01-T09, T13, E10, E16.

### Decisioni prese dall'AI (da rivedere)
- T03 ("ciclo degenere collineare"): i cicli collineari non formano facce nel grafo; sono rilevati a parte (`degenerate_cycles`) e, in più, una stanza con area < 0,25 m² è errore. La soglia 0,25 m² è una scelta, non dalla specifica.
- `add_wall` rifiuta spessore ≤ 0 o coordinate non finite (E10) ma accetta muri di lunghezza zero, così la UI potrà mostrarli e la validazione li segnala (T01).
- "Nessun router sul piano": implementato come errore solo se il progetto non ha alcun router (un avviso per piano sarebbe rumore nei progetti multi-piano).
- Default aggiunti: sensibilità −90 dBm, soglia zone morte −75 dBm (spec F4.3), potenza TX 20 dBm e guadagno 3 dBi per il router generico.

### Motivazione
Congelare i nomi dei campi prima dello schema JSON di it-03.

---

## Prompt 04 (it-03)

### Contesto
Persistenza del progetto e database router.

### Prompt
```
procedi con la it 3
```

### Output utile
Schema JSON v1 (DTO separati), migrazione di prova v0→v1, scrittura atomica, controllo di integrità, DB router incorporato + utente, preferenze, test T41-T45, T47-T50, E06, E15, E18.

### Decisioni prese dall'AI (da rivedere)
- DTO separati dal dominio invece di derivare serde sui tipi di dominio: più codice, ma il formato su disco non dipende dai nomi interni (D17).
- Tabelle come mappe per nome di materiale (non array indicizzati) e tutti e 5 i materiali obbligatori.
- Voce del DB router = `RouterEntry` con guadagno unico e larghezze di canale opzionali (default 40/160 MHz); il progetto conserva comunque il `RouterSpec` completo. La bozza di `api-notes.md` è stata adeguata ai tipi reali (sensibilità unica, id numerici).
- DB utente illeggibile: l'app parte lo stesso ma non lo riscrive mai (rifiuta aggiunte/rimozioni).
- `preferences.rs` aggiunto anche se non nell'elenco file (lo scope lo cita).
- v0 fittizia: `title`→`name`, `grid_cm`→`grid_m`, `app_version` aggiunto.

### Motivazione
Evitare perdita di dati utente e silenzi: ogni errore di file ha un messaggio e una chiave i18n; il test E15 ha confermato che il round-trip esatto dei float richiede `float_roundtrip`.

---

## Prompt 05 (it-09)

### Contesto
Prestazioni e degradazione controllata. Rischio R1 del piano: la UTD con diffrazione multipla poteva non stare nei 60 s.

### Prompt
```
procedi con la it 9
```

### Output utile
Misura prima di ottimizzare: il piano di riferimento richiedeva già solo 23 ms, il collo di bottiglia vero era un piano grande
e molto partizionato (2000 m²: D=2 a 13.6 ms/cella). Tre ottimizzazioni con risultati identici bit a bit (catene di diffrazione
per router, potatura del fascio per le riflessioni di ordine 2, potatura prima del coefficiente UTD); modulo `degrade` con sonda,
livelli L0-L5 e riavvii; avvisi nella UI.

### Decisioni prese dall'AI (da rivedere)
- **Nessun cambio dei default** (R=2, D=2): il riferimento resta a L0 con ampio margine, quindi il task 7 (ridurre D) non serve.
- L0 = configurazione dell'utente senza tetti (la tabella dell'architettura indicava "2/2", che avrebbe degradato chi sceglie D=3).
- Budget per tentativo (non complessivo) e controllo della proiezione tra il 10% e il 50% delle righe.
- Con il budget attivo la scelta del livello dipende dalla macchina: il risultato è deterministico solo a parità di livello. Dichiarato.
- Nuovo metodo `probe_cost` nel trait `PropagationModel` (il modello sa separare preparazione e celle).

### Motivazione
Rispettare la scelta dell'utente (UTD completa di default) senza far aspettare minuti sui piani grandi, e dire sempre con quali
parametri è stato calcolato il risultato.

---

## Prompt 06 (it-10)

### Contesto
Risultati, throughput, zone morte ed export: primo flusso completo dal disegno al PNG.

### Prompt
```
procedi con la it 10
```
poi `Sì, parti` (approvazione del piano con lo schema v2).

### Output utile
Tabella del throughput nel progetto (schema v2 con migrazione), throughput e zone morte calcolati dalla potenza salvata,
palette accessibile verificata con simulazione di discromatopsie, legenda nel canvas, pannello Risultati con disclaimer,
parametri avanzati nascosti di default, export PNG (screenshot e CPU) e JSON.

### Decisioni prese dall'AI (da rivedere)
- **Schema v2** con `tables.throughput` (approvato dall'utente); il modulo `schema` descrive solo l'ultima versione.
- Valori della tabella verificati sulle tabelle MCS degli standard: corretti i fattori di larghezza della bozza; MCS 12-13 di 802.11be lasciati come approssimazione dichiarata.
- Palette originale interpolata in OKLab tra i cinque colori di riferimento di viridis (CC0), non copiata.
- Scala dei dBm fissa −90…−30 dBm; scala dei Mbps adattiva.
- Un risultato per (piano, banda); soglia e sensibilità non rendono il risultato "non aggiornato".
- Legenda dipinta dentro il canvas, così l'export PNG è un semplice ritaglio dello screenshot.

### Motivazione
Rendere usabile il risultato da un utente non esperto (disclaimer sempre visibile, linguaggio semplice, tratteggio leggibile
anche senza colori) senza far ripetere la simulazione per i parametri di sola lettura.

## Prompt 07 (it-11)

### Contesto
Calibrazione con misure reali: import del CSV, fit per banda, report prima/dopo, scelta di applicare.

### Prompt
```
procedi con la it 11
```
poi `Sì, parti` (approvazione del piano).

### Output utile
Parser del CSV con errori per riga, Nelder-Mead originale con vincoli di box e 5 partenze deterministiche, obiettivo con
regolarizzazione sui soli parametri identificabili, report RMSE/MAE/bias/massimo su addestramento e validazione, pannello di
calibrazione con linguaggio semplice e marcatori sulla mappa, applicazione annullabile.

### Decisioni prese dall'AI (da rivedere)
- Parametri applicati alle tabelle esistenti, senza cambio di schema (D27); il report non si salva.
- Box delle attenuazioni `[0.1·θ0, max(5·θ0, 0.5)]` dB/cm; previsioni limitate a −110 dBm.
- Materiali identificabili = attraversati dalla tratta diretta verso le misure di addestramento; solaio non calibrato.
- SplitMix64 proprio per split e partenze (D28).

### Motivazione
Ridurre l'errore del modello vicino alle misure senza nascondere che altrove resta un'approssimazione; nessuna modifica
al progetto finché l'utente non sceglie Applica.

---

## Prompt 08 (it-12)

### Contesto
Hardening: golden di regressione, casi limite rimasti, i18n, accessibilità, messaggi d'errore, bug.

### Prompt
```
procedi con la it 12
```
poi `Sì, parti` (approvazione del piano).

### Output utile
Golden su 40 sonde, test E02/E08/E11/E14, NFR-04/NFR-09, proptest del parser CSV. Il proptest ha trovato un bug reale
(numeri di riga sbagliati con CRLF, B02); la prova manuale ha trovato il dettaglio inglese nei dialoghi (B04).

### Decisioni prese dall'AI (da rivedere)
- Golden generati alla prima esecuzione e rivisti a mano contro le formule (nessun golden precedente da confrontare).
- Colore di avviso dipendente dal tema invece di un colore unico (nessun colore unico passa 4.5:1 su entrambi i temi).
- Avvio senza router rifiutato prima del job.

### Motivazione
Congelare il comportamento del modello prima del rilascio e chiudere i casi limite senza aggiungere funzionalità.

---

## Prompt 09 (it-13)

### Contesto
Rilascio: matrice completa, smoke test finale, correzione dei bug residui, workflow di release, note di rilascio.

### Prompt
```
procedi con la it 13
```
poi `Sì, parti` (approvazione del piano).

### Output utile
Smoke test completo su macOS con controllo del computer (apri, disegna, simula, esporta, calibra, drag e rotazione del
router): tre bug trovati solo usando l'app come un utente (B06 heatmap del progetto precedente, B07 pannello che copre
la pianta, B08 "Ctrl+Z" su macOS). `release.yml` + `scripts/package.sh` provati in locale; build riproducibile verificata.

### Decisioni prese dall'AI (da rivedere)
- Nessuna pubblicazione su crates.io (`publish = false`): distribuzione solo da GitHub Releases (D33).
- T65 dichiarato parziale invece che superato: Windows e Linux non provati a mano.
- Pannelli laterali limitati al 35 % della finestra (D32).
- Merge su `main`, tag e push lasciati all'approvazione esplicita dell'utente.

### Motivazione
Il test manuale finale era l'unico modo di vedere difetti di integrazione tra pannelli e stato (B06, B07) che i test
unitari non coprivano.

---

## Osservazioni finali

**Prompt più efficaci.** Quelli corti che rimandavano a un file di iterazione ben scritto ("procedi con la it N"): il
contesto stava in `docs/`, non nel prompt, e ogni iterazione partiva da scope, task e test già definiti. Anche il
passaggio "piano → conferma → implementazione" ha funzionato: le scelte discutibili (schema v2, default del budget)
sono emerse prima del codice.

**Output meno utile o fuorviante.** Le bozze iniziali della documentazione contenevano valori plausibili ma non
verificati (fattori di larghezza delle tabelle MCS, la tabella dei livelli di degradazione "2/2"): sono stati corretti
solo quando il codice e i test li hanno messi alla prova (it-09, it-10). Anche i primi golden sono nati dall'output del
codice stesso e hanno richiesto una revisione a mano contro le formule.

**Dove l'AI ha migliorato il processo.** Test analitici e golden scritti insieme al modello; proptest che ha trovato un
bug reale (B02); quality gate ripetuto a ogni iterazione; documentazione aggiornata nello stesso branch del codice. Il
test dell'interfaccia eseguito dall'AI con il controllo del computer ha trovato B04, B06, B07 e B08.

**Correzioni e rifiuti.** Errori di compilazione e di API corretti al primo gate (firme di closure, nomi di campo JSON);
un contatore di righe CSV sbagliato al primo tentativo; durante il test manuale l'AI ha dovuto distinguere un artefatto
dello strumento (click in background recapitati due volte) da un bug dell'app, verificandolo prima di cambiare codice.

**Cosa fare diversamente.** Prevedere fin da it-04 uno smoke test manuale (o automatico dell'interfaccia) per ogni
iterazione con UI, invece di concentrarlo alla fine; avere macchine o runner Windows e Linux per le prove manuali;
congelare prima i valori di riferimento delle tabelle fisiche, con le fonti, invece di correggerli strada facendo.
