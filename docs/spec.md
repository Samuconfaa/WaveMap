# Specifica del progetto

## Titolo del progetto

**WaveMap RF** (nome provvisorio, disponibilità su crates.io e GitHub da verificare prima della pubblicazione).

## Descrizione sintetica

Applicazione desktop in Rust che permette di disegnare la pianta di una casa, di un ufficio o di
un appartamento, di posizionare uno o più router Wi-Fi e di simulare la propagazione radio con
ray tracing 2D. Il risultato è una heatmap della potenza ricevuta in dBm, una stima del throughput
in Mbps e l'individuazione delle zone morte, per decidere dove piazzare i router.

## Utente target

- Singolo utente, uso personale, su desktop (Windows, macOS, Linux).
- Contesto: a casa o in ufficio, mentre valuta dove mettere o come sostituire un router.
- Obiettivo principale: capire dove il segnale è debole e come migliorarlo.
- **Non è un esperto di radio.** La UI usa un linguaggio semplice di default ("potenza del segnale", "zona senza copertura") e mostra i parametri avanzati (esponente di perdita, ordine di riflessione/diffrazione, tabelle) solo in modalità avanzata.

## Problema affrontato

Le zone morte Wi-Fi dipendono da muri, materiali, piani e posizione del router, e sono difficili
da prevedere a occhio. Gli strumenti professionali sono costosi e complessi. WaveMap RF offre una
simulazione locale, comprensibile e calibrabile con poche misure reali.

## Obiettivi del progetto

- O1: disegnare una pianta multi-piano con muri, stanze, porte e finestre, con materiali e spessori.
- O2: posizionare router (da database o personalizzati) e simulare la copertura con ray tracing 2D.
- O3: mostrare heatmap dBm, throughput Mbps e zone morte con soglia configurabile.
- O4: calibrare il modello con misure reali per ridurre l'errore.
- O5 (secondario): esportare la heatmap in PNG e il progetto in JSON.
- O6 (secondario): mantenere il modello di propagazione sostituibile (trait).
- O7: dichiarare in modo esplicito l'accuratezza limitata (5-10 dB prima della calibrazione).

## Funzionalità obbligatorie

### F1. Editor della pianta (2D)
- F1.1: disegno su griglia di muri, stanze, porte e finestre; angoli liberi con snap alla griglia opzionale.
- F1.2: ogni muro ha materiale (cartongesso, mattone, cemento armato, vetro, legno) e **spessore in cm**.
- F1.3: le stanze sono derivate da cicli chiusi di muri; l'utente può assegnare un nome.
- F1.4: porte con stato **aperta/chiusa** e finestre; ognuna ha larghezza, posizione sul muro e materiale.
- F1.5: più piani, ognuno con la propria pianta e il materiale del solaio.
- F1.6: annulla/ripristina (storico a snapshot, profondità 100).
- F1.7: salvataggio e caricamento progetti (`.wmap.json`).

### F2. Gestione router
- F2.1: database router fornito con l'app (JSON versionato, incorporato nel binario).
- F2.2: l'utente può aggiungere voci personalizzate (salvate nella cartella di configurazione utente).
- F2.3: campi obbligatori: modello, potenza TX in dBm per 2.4 GHz e 5 GHz, guadagno antenna in dBi, standard Wi-Fi (n, ac, ax, be), numero di antenne.
- F2.4: posizionamento su un piano con posizione, altezza e orientamento; più router per progetto.
- F2.5: pattern d'antenna omnidirezionale di default; opzione "settoriale" (larghezza di fascio, rapporto avanti/indietro).

### F3. Simulazione di propagazione
- F3.1: ray tracing 2D con riflessioni (ordine max 2, configurabile), diffrazione **UTD con diffrazione multipla** (ordine max configurabile) sugli spigoli dei muri.
- F3.2: bande 2.4 GHz e 5 GHz simulate separatamente. La banda 6 GHz è fuori scope.
- F3.3: attenuazione dei materiali in **dB/cm per banda** (tabella configurabile) moltiplicata per lo spessore e per il fattore di obliquità.
- F3.4: simulazione per piano; budget **60 s per piano** su desktop tipico (4 core / 8 GB, pianta di riferimento 150 m² per piano, 2 piani).
- F3.5: avanzamento in tempo reale e annullamento. L'annullamento non altera il progetto.
- F3.6: degradazione controllata se il budget è a rischio (vedi `architecture.md`), con avviso all'utente.
- F3.7: più router sullo stesso piano: la heatmap usa il **miglior server** per cella.
- F3.8: router su piani diversi: attenuazione tra piani come termine additivo per solaio (dB per banda, per materiale del solaio).

### F4. Visualizzazione dei risultati
- F4.1: heatmap della potenza ricevuta (dBm) per banda e per piano.
- F4.2: throughput stimato (Mbps) da potenza ricevuta, standard, larghezza di canale e numero di stream.
- F4.3: zone morte sotto soglia configurabile (default −75 dBm, intervallo −110…−40 dBm), evidenziate con tratteggio oltre al colore.
- F4.4: legenda con scala numerica; palette adatta ai daltonici (tipo viridis).
- F4.5: disclaimer di accuratezza visibile nella schermata dei risultati.

### F5. Calibrazione
- F5.1: import CSV con colonne `x,y,floor,dbm,band`.
- F5.2: fit di attenuazione dei materiali (dB/cm) e esponente di perdita per banda, con ottimizzatore Nelder-Mead e vincoli di box.
- F5.3: minimo 10 misure per banda, regolarizzazione verso i default, 20% delle misure tenuto come validazione.
- F5.4: report dell'errore residuo (RMSE, MAE, bias) su addestramento e validazione, prima e dopo.
- F5.5: l'utente decide se applicare i parametri calibrati al progetto.

### F6. Export
- F6.1: heatmap PNG con vista e legenda correnti.
- F6.2: progetto JSON.

## Funzionalità opzionali

- FO1: immagine di sfondo per ricalcare una pianta esistente (fuori scope v1).
- FO2: banda 6 GHz (fuori scope v1).
- FO3: mobili e persone (simulazione statica in v1).
- FO4: pattern d'antenna da file (v1: solo omni e settoriale parametrico).
- FO5: sostituzione del modello con uno alternativo (predisposta dal trait `PropagationModel`).
- FO6: installer nativi (v1: archivi zip/tar per sistema operativo).

## Requisiti non funzionali

- NFR-01 Linguaggio: Rust stable, edition 2024. GUI: egui/eframe.
- NFR-02 Persistenza: JSON con `schema_version`; i file di versioni precedenti si caricano (migrazione) oppure falliscono con messaggio chiaro.
- NFR-03 Accuratezza: errore atteso 5-10 dB prima della calibrazione, dichiarato in UI e documentazione.
- NFR-04 Prestazioni: un piano in al massimo 60 s sul desktop di riferimento; la UI non si blocca mai (target: frame < 50 ms durante la simulazione).
- NFR-05 Affidabilità: piani non validi (muri aperti, stanze di dimensione zero, router fuori dalla pianta o dentro un muro) sono rilevati e segnalati prima della simulazione.
- NFR-06 Portabilità: Windows, macOS, Linux.
- NFR-07 Test: unit test su modello di propagazione, tabella di attenuazione, mapping del throughput; regressione su pianta di riferimento con risultati noti.
- NFR-08 Nessuna chiamata di rete a runtime. Database router locale.
- NFR-09 Determinismo: stesso input, stesso risultato a prescindere dal numero di thread.
- NFR-10 Internazionalizzazione: UI in italiano e inglese.
- NFR-11 Licenza: MIT OR Apache-2.0; nessun codice copyleft riutilizzato.
- NFR-12 Sicurezza: nessun `unsafe`; input (JSON, CSV) validati con limiti di dimensione.

## User stories

- US-01: Come utente voglio disegnare i muri della mia casa scegliendo il materiale, per rappresentare la pianta reale.
- US-02: Come utente voglio indicare porte aperte o chiuse, per vedere l'effetto sul segnale.
- US-03: Come utente voglio scegliere il mio router da una lista (o aggiungerlo), senza conoscere i dettagli RF.
- US-04: Come utente voglio trascinare il router nella pianta e rivedere la copertura, per trovare la posizione migliore.
- US-05: Come utente voglio vedere le zone morte evidenziate, per capire dove manca il segnale.
- US-06: Come utente voglio un'indicazione in Mbps, per capire se la velocità è sufficiente.
- US-07: Come utente voglio importare qualche misura reale, per rendere la simulazione più vicina alla mia casa.
- US-08: Come utente voglio annullare una simulazione lunga senza perdere il lavoro.
- US-09: Come utente voglio essere avvisato se la pianta non è valida, prima di perdere tempo.
- US-10: Come utente voglio esportare la mappa in PNG, per condividerla.
- US-11: Come utente voglio che l'app mi dica quanto è affidabile il risultato.
- US-12: Come utente daltonico voglio una scala colori leggibile.

## Schermate principali

| Schermata | Scopo | Dati mostrati | Azioni possibili |
|---|---|---|---|
| Piano (editor) | Disegnare la pianta | Griglia, muri, stanze, porte, finestre, router | Disegnare, selezionare, modificare, annulla/ripristina, cambiare piano |
| Router | Scegliere e posizionare router | Database router, router del progetto | Aggiungere voce personalizzata, piazzare, spostare, ruotare |
| Risultati | Vedere la copertura | Heatmap dBm/Mbps, zone morte, legenda, statistiche di copertura, disclaimer | Cambiare banda/piano/soglia, avviare/annullare simulazione, esportare PNG |
| Calibrazione | Allineare il modello alle misure | Tabella misure, errori prima/dopo, parametri calibrati | Importare CSV, avviare fit, applicare/scartare |
| Impostazioni | Parametri | Risoluzione griglia, sensibilità ricevitore, tabelle, modalità avanzata | Modificare, ripristinare default |
| Pannello validazione | Problemi del piano | Elenco errori/avvisi con posizione | Cliccare per localizzare |

## Navigazione prevista

Finestra singola con barra dei menu (File, Modifica, Vista, Aiuto) e un selettore di modalità
(Piano / Router / Risultati / Calibrazione). Il canvas centrale è condiviso (pan e zoom
persistenti); i pannelli laterali cambiano con la modalità. Un selettore di piano e di banda è
sempre visibile. I pannelli avanzati sono dietro un interruttore "Modalità avanzata".

## API esterne

Nessuna a runtime. Interfacce dati locali documentate in `docs/api-notes.md`
(JSON router, CSV calibrazione, JSON progetto, tabelle attenuazione e throughput).

## Dati locali

- Progetto: `.wmap.json` scelto dall'utente (comprende snapshot dei router usati e dei parametri).
- Database router incorporato (sola lettura) e database utente nella cartella di configurazione del sistema.
- Preferenze dell'app (lingua, modalità avanzata) nella cartella di configurazione.
- CSV di misure: input temporaneo, non conservato.
- Export: PNG e JSON nel percorso scelto.

## Permessi richiesti

- [ ] Rete (non richiesta)
- [x] Accesso al file system tramite dialoghi di apertura/salvataggio (`rfd`)
- [ ] Altro: nessuno

## Vincoli

- Applicazione single-user, nessun backend, nessuna rete.
- Rust per tutta la logica applicativa.
- Crate ben mantenute; ogni crate per geometria/numerica motivata in `architecture.md`.
- Tempo di simulazione: ≤ 60 s per piano sul desktop di riferimento.
- Implementazione originale: nessun codice copyleft.

## Decisioni confermate (da chiarimenti)

| Tema | Decisione |
|---|---|
| Riflessioni | Ordine massimo 2, configurabile |
| Diffrazione | UTD con diffrazione multipla (ordine massimo configurabile, default 2) |
| Attenuazione muri | dB/cm per banda × spessore del muro (× fattore di obliquità) |
| Porte | Stato aperta/chiusa; porta aperta = apertura nel muro |
| Angoli dei muri | Liberi, con snap alla griglia opzionale |
| Tra piani | Termine additivo per solaio; nessun raggio 3D |
| Più router | Miglior server per cella |
| Banda 6 GHz | Fuori scope v1 |
| Throughput | Canali larghi: 40 MHz a 2.4 GHz, 160 MHz a 5 GHz; stream = antenne del router (limitato dallo standard) |
| Ottimizzatore | Nelder-Mead proprio con vincoli di box |
| Fit | Min 10 misure/banda, regolarizzazione, 20% validazione |
| Lingua | UI IT+EN, docs in italiano, codice in inglese |
| Sfondo pianta | Fuori scope v1 |
| Crate | eframe/egui, serde, serde_json, csv, png, rfd, rayon, thiserror, anyhow, glam, proptest; più `directories` (giustificata in architecture.md) |
| Riferimento prestazioni | 4 core / 8 GB, 150 m² per piano, 2 piani |
| Packaging | CI GitHub Actions su 3 OS, archivi zip/tar per OS |
| Licenza / MSRV | MIT OR Apache-2.0 / ultima stable |

## Criteri di accettazione

- **F1** — Dato un piano vuoto, quando l'utente disegna quattro muri chiusi di cartongesso e li chiude, allora viene riconosciuta una stanza e il pannello di validazione non mostra errori.
- **F1 (undo)** — Dato un muro appena disegnato, quando l'utente preme Annulla, allora il muro scompare; con Ripristina ricompare identico.
- **F2** — Dato il database router, quando l'utente seleziona un modello e clicca sulla pianta, allora il router viene piazzato nel punto con altezza e orientamento di default.
- **F2 (custom)** — Dato un modello non presente, quando l'utente inserisce TX 2.4/5 GHz, guadagno, standard e antenne, allora la voce è salvata e riproposta al riavvio; con TX mancante o zero la voce è rifiutata con messaggio.
- **F3** — Dato un piano valido con un router, quando l'utente avvia la simulazione, allora compaiono barra di avanzamento e pulsante Annulla e, al termine, la heatmap.
- **F3 (annulla)** — Dato che una simulazione è in corso, quando l'utente preme Annulla, allora la simulazione si ferma entro 1 secondo e il progetto è identico a prima.
- **F3 (analitico)** — Dato un router a 20 dBm con guadagno 3 dBi e nessun muro, quando si legge la potenza a 5 m a 2.4 GHz con esponente 2.0, allora il valore è circa −31.2 dBm (±0.1 dB).
- **F3 (muro)** — Dato un muro di cartongesso da 10 cm con 0.30 dB/cm tra router e punto, quando si legge la potenza, allora è inferiore di circa 3.0 dB rispetto al caso senza muro (incidenza normale).
- **F3 (grande)** — Dato un piano che supererebbe 60 s, quando si avvia la simulazione, allora l'app riduce ordine di diffrazione/riflessione o risoluzione e mostra un avviso con i parametri usati.
- **F4** — Dato un risultato, quando l'utente imposta la soglia a −70 dBm, allora le zone morte si aggiornano senza rieseguire la simulazione e sono distinguibili anche senza colore (tratteggio).
- **F5** — Dato un CSV con almeno 10 misure per banda, quando l'utente avvia la calibrazione, allora vede RMSE/MAE/bias prima e dopo, su addestramento e validazione, e può applicare o scartare i parametri.
- **F5 (errori)** — Dato un CSV con una riga fuori dalla pianta o con piano inesistente, quando lo importa, allora la riga è rifiutata con numero di riga e motivo, e le altre sono usate.
- **F6** — Dato un risultato visibile, quando l'utente esporta in PNG, allora il file contiene heatmap e legenda della vista corrente.
- **Validazione** — Dato un router dentro un muro o fuori dalla pianta, quando l'utente avvia la simulazione, allora la simulazione non parte e l'errore indica quale router e dove.
- **Persistenza** — Dato un file con schema più vecchio, quando viene aperto, allora è migrato; con schema più recente è rifiutato con messaggio che indica la versione richiesta.

## Casi limite da considerare

- EC-01: muri che non chiudono una stanza (stanza non definita); estremità libere segnalate.
- EC-02: router dentro un muro o fuori dalla pianta.
- EC-03: piani molto grandi che superano il budget di tempo (degradazione e avviso).
- EC-04: router su piani diversi (attenuazione tra piani, materiale del solaio per piano).
- EC-05: dati di calibrazione fuori dalla pianta o con piano incoerente.
- EC-06: parametri router zero o mancanti nel database.
- EC-07: simulazione annullata a metà: nessuna corruzione dello stato.
- EC-08: file di progetto con schema vecchio (migrazione) o più recente (errore chiaro).
- EC-09: muri di lunghezza zero, duplicati o sovrapposti.
- EC-10: apertura (porta/finestra) più larga del muro o fuori dal muro.
- EC-11: CSV malformato, vuoto, con numeri non validi o enorme (limite di dimensione).
- EC-12: tabella di attenuazione o di throughput con valori negativi, NaN o non monotoni.
- EC-13: salvataggio interrotto (scrittura atomica: il file precedente resta integro).
- EC-14: nessun router nel progetto (simulazione non avviabile, messaggio chiaro). I router di altri piani servono il piano scelto attraverso il solaio (T25).

## Rischi principali

- R1: costo computazionale di UTD con diffrazione multipla (vedi `plan.md`, mitigazione: degradazione e accelerazione spaziale).
- R2: correttezza fisica dei coefficienti di diffrazione e riflessione per muri spessi e dielettrici.
- R3: valori di attenuazione di default non rappresentativi (mitigazione: calibrazione, disclaimer).
- R4: calibrazione sotto-determinata con poche misure.
- R5: API di screenshot di egui per l'export PNG (mitigazione: export CPU di riserva).
- R6: disponibilità del nome su crates.io/GitHub.

## Versione MVP

L'MVP (fine it-10) permette di: disegnare una pianta a più piani con muri/porte/finestre e materiali;
posizionare uno o più router dal database; validare la pianta; simulare un piano per banda con
riflessioni e diffrazione (con progresso e annullamento); vedere heatmap dBm, throughput e zone
morte con legenda accessibile; salvare e caricare il progetto; esportare la heatmap in PNG. La
calibrazione (it-11) e la rifinitura (it-12, it-13) completano la v0.1.0.
