# Piano di lavoro

## Titolo del progetto

WaveMap RF

## Obiettivo del piano

Trasformare la specifica (`docs/spec.md`) in un progetto sviluppabile con 13 iterazioni
incrementali, ciascuna su un branch dedicato, con test che verificano il modello fisico prima della
UI che lo mostra. Il numero di iterazioni deriva dalla complessità reale: editor (4), motore di
simulazione (4), risultati e calibrazione (2), rifinitura (3, di cui l'ultima è release).

## Architettura prevista

- Pattern: tre strati: `core` (dominio, senza UI), `sim` (propagazione dietro trait), `app` (egui, stato e comandi).
- UI: egui/eframe, finestra singola con modalità (Piano, Router, Risultati, Calibrazione).
- Calcolo: thread di lavoro + rayon; cancellazione con flag atomico; snapshot immutabile del progetto.
- Persistenza: JSON con `schema_version`, scrittura atomica, migrazioni.
- Numerica: `glam` per la geometria 2D; Nelder-Mead scritto in proprio.
- Dettagli: `docs/architecture.md`.

## Struttura prevista delle cartelle

```
ProjectRoot/
├─ .git/
├─ .gitignore
├─ CLAUDE.md
├─ README.md
├─ Cargo.toml                       ← workspace (it-01)
├─ Cargo.lock
├─ .github/workflows/ci.yml         ← it-01, release in it-13
├─ docs/
│  ├─ spec.md  plan.md  architecture.md  test-matrix.md  prompt-log.md  api-notes.md
│  └─ iterations/it-01.md ... it-15.md
└─ src/
   ├─ wavemap-core/
   │  ├─ Cargo.toml
   │  ├─ data/routers.json          ← database router incorporato (it-03)
   │  ├─ src/{lib.rs, error.rs, geometry.rs, materials.rs, settings.rs, validation.rs,
   │  │       router_db.rs, measurements.rs}
   │  ├─ src/model/{project.rs, floor.rs, wall.rs, opening.rs, room.rs, router.rs}
   │  ├─ src/persistence/{mod.rs, schema_v1.rs, migrate.rs}
   │  └─ tests/
   ├─ wavemap-sim/
   │  ├─ Cargo.toml
   │  ├─ src/{lib.rs, model_trait.rs, scene.rs, pathloss.rs, walls.rs, reflections.rs,
   │  │       diffraction.rs, combine.rs, interfloor.rs, throughput.rs, deadzone.rs,
   │  │       job.rs, degrade.rs}
   │  ├─ src/calibration/{mod.rs, nelder_mead.rs, objective.rs, report.rs}
   │  └─ tests/fixtures/            ← piante di riferimento e golden
   └─ wavemap-app/
      ├─ Cargo.toml
      ├─ assets/i18n/{it.json, en.json}
      └─ src/{main.rs, app.rs, state.rs, jobs.rs, export.rs, i18n.rs}
         src/ui/{canvas.rs, tools.rs, colormap.rs, legend.rs}
         src/ui/panels/{plan.rs, routers.rs, results.rs, calibration.rs, settings.rs, validation.rs}
```

## Dipendenze previste

| Dipendenza | Motivo | Obbligatoria / Opzionale |
|---|---|---|
| eframe / egui | GUI desktop multipiattaforma | Obbligatoria |
| serde, serde_json | Persistenza JSON, database router, tabelle | Obbligatoria |
| csv | Import misure di calibrazione | Obbligatoria |
| png | Scrittura PNG dell'export | Obbligatoria |
| rfd | Dialoghi apri/salva file nativi | Obbligatoria |
| rayon | Parallelismo della simulazione | Obbligatoria |
| thiserror | Errori tipizzati nelle librerie | Obbligatoria |
| anyhow | Errori nel livello applicazione | Obbligatoria (solo app) |
| glam | Vettori 2D/3D `f64` (DVec2, DVec3) | Obbligatoria |
| directories | Cartella di configurazione per DB utente e preferenze (aggiunta, giustificata in architecture.md) | Obbligatoria |
| proptest | Test property-based (geometria, parsing) | Opzionale (dev) |

## Iterazioni previste

| It. | Branch | Obiettivo | Risultato atteso |
|---|---|---|---|
| 01 | `it-01-workspace-setup` | Workspace, crate, CI, finestra vuota, errori, log | `cargo run` apre una finestra; CI verde su 3 OS |
| 02 | `it-02-domain-model` | Modello dati, geometria, materiali, validazione | Un piano si crea da codice e viene validato (T01-T13) |
| 03 | `it-03-persistence-routerdb` | Persistenza JSON con schema, migrazioni, DB router | Save/load round-trip; DB router incorporato e utente |
| 04 | `it-04-plan-editor` | Editor della pianta, multi-piano, undo/redo | Si disegna e salva una pianta completa dalla UI |
| 05 | `it-05-router-placement` | UI router e posizionamento | Router piazzati, spostati, ruotati; DB personalizzabile |
| 06 | `it-06-pathloss-core` | Scene, path loss, muri dB/cm, tra piani, job, best server | Golden analitici passano; simulazione LOS+muri con progresso/annulla |
| 07 | `it-07-reflections` | Riflessioni col metodo delle immagini (ordine ≤ 2) | Test di riflessione e combinazione di potenza passano |
| 08 | `it-08-diffraction-utd` | Diffrazione UTD multipla, parallelismo | Test di diffrazione e determinismo passano |
| 09 | `it-09-performance-degrade` | Accelerazione spaziale, stima costo, degradazione | Piano di riferimento < 60 s; piano grande degrada con avviso |
| 10 | `it-10-results-export` | Heatmap, throughput, zone morte, legenda, PNG, disclaimer | **MVP**: flusso completo disegno → simulazione → risultato → PNG |
| 11 | `it-11-calibration` | Import CSV, fit Nelder-Mead, report residuo | Calibrazione end-to-end con recupero dei parametri su dati sintetici |
| 12 | `it-12-hardening-regression` | Regressione, proptest, i18n completo, accessibilità, edge case | Tutti i test della matrice eseguiti; bug aperti classificati |
| 13 | `it-13-release` | Rifinitura, testing finale, stabilizzazione, packaging | Release v0.1.0 su `main` con archivi per 3 OS |
| 14 | `it-14-app-icon` | Icona dell'applicazione con angoli arrotondati (dopo v0.1.0) | Icona su finestra, barra delle applicazioni e Dock; file `.icns` |
| 15 | `it-15-ux-fixes` | Scala della heatmap, lingua e tema dal menu, preferenze, etichette, test UTD indipendente | Difetti D1-D6 della verifica del 16 nov 2026 chiusi; candidata a v0.1.1 |

Dettaglio di ogni iterazione in `docs/iterations/it-XX.md`.

## Milestone

| Milestone | Iterazioni | Criterio |
|---|---|---|
| M1 Editor | 01-05 | Una pianta multi-piano con router si disegna, valida, salva e ricarica |
| M2 Motore | 06-09 | Simulazione corretta (golden), parallela, deterministica, nel budget di tempo |
| M3 MVP | 10 | Flusso completo con risultati e PNG |
| M4 Calibrazione | 11 | Fit con report residuo |
| M5 Release | 12-13 | Matrice di test completa, pacchetti per 3 OS, tag `v0.1.0` |

## Esito del piano

Al 16 nov 2026 tutte le 13 iterazioni sono completate e le milestone M1-M5 raggiunte, con una
riserva su M5: lo smoke test manuale (T65) è stato eseguito solo su macOS; Windows e Linux sono
coperti da build e test della CI. La matrice chiude con 87 test su 88 passati e 1 parziale (T65),
8 bug trovati e risolti (B01-B08), nessun bug aperto. La release `v0.1.0` è prodotta da
`release.yml` al push del tag su `main`.

Prossima versione (da pianificare): sfondo immagine (FO1), banda 6 GHz (FO2), percorsi misti
riflessione + diffrazione, installer nativi e firma del codice (FO6), smoke test manuale su
Windows e Linux.

## Dipendenze tra iterazioni

- 01 → 02 → 03 → 04 → 05 (catena dell'editor).
- 06 dipende da 02 (modello e validazione) e da 03 (router/tabelle); non dipende dalla UI. In un team 06-09 potrebbero procedere in parallelo a 04-05.
- 07 → 08 → 09 (ciascuna estende lo stesso motore).
- 10 dipende da 05 (UI router) e 09 (motore nel budget).
- 11 dipende da 06-09 (valutazione sui punti) e da 10 (UI risultati).
- 12 dipende da 10 e 11. 13 dipende da 12.

## Rischi tecnici

| Rischio | Probabilità | Impatto | Mitigazione |
|---|---|---|---|
| UTD con diffrazione multipla troppo costosa per 60 s | Alta | Alto | Accelerazione spaziale, grafo di visibilità spigoli, tetto ai raggi, stima del costo e degradazione (it-09); ordine di diffrazione configurabile |
| Correttezza fisica UTD/riflessioni (muri spessi, dielettrici) | Media | Alto | Test analitici (semipiano, specchio), confronto con letteratura (Kouyoumjian-Pathak, ITU-R P.2040), dichiarare le approssimazioni |
| Valori di default dei materiali poco rappresentativi | Media | Medio | Tabella configurabile, calibrazione, disclaimer 5-10 dB |
| Calibrazione sotto-determinata | Media | Medio | Min 10 misure/banda, regolarizzazione, validazione 20%, avvisi |
| Non determinismo con rayon | Media | Medio | Ordine di somma fisso per cella; test T27 |
| API screenshot egui per PNG | Media | Basso | Export CPU di riserva (stessa palette) |
| Rilevamento stanze con geometria libera (angoli arbitrari) | Media | Medio | Tolleranza 1 cm, test con proptest, segnalazione di casi ambigui |
| Throughput 160 MHz / stream = antenne: stima ottimistica | Alta | Basso | Etichetta "stima massima teorica", tabella modificabile |
| Disponibilità del nome su crates.io/GitHub | Media | Basso | Verificata in it-01 e it-13: `wavemap-rf` libero su crates.io, nessun "WaveMap RF" su GitHub. Chiuso: distribuzione solo da GitHub Releases, crate non pubblicate |
| Differenze di rendering tra OS (egui/OpenGL) | Bassa | Medio | CI su 3 OS e smoke test manuale |
| Tempi stretti | Media | Alto | MVP a it-10; 11-13 a priorità decrescente |

## Raccomandazioni sulle skill

Creare tre skill all'inizio di it-01 (le proposte sono nella conversazione di generazione):

1. `wavemap-iteration`: avvio/chiusura iterazione, branch `it-XX-<slug>`, log del file di iterazione, merge `--no-ff`. Si usa in tutte le 13 iterazioni.
2. `wavemap-quality-gate`: fmt, clippy, test, aggiornamento `docs/test-matrix.md`. Si usa a fine di ogni iterazione.
3. `wavemap-golden`: gestione dei golden di regressione (it-06, 08, 12): rigenerazione e revisione delle differenze in dB.

Skill di terze parti da valutare: `dataviz` (verifica palette daltonico-sicura in it-10), `docs` (se si vuole pubblicare la documentazione come documento condiviso).

## Strategia di testing

- Unit test accanto al codice per: modello di propagazione, tabella di attenuazione, mapping del throughput (requisito esplicito).
- Test analitici: free-space, muro singolo, specchio, semipiano; precedono la UI corrispondente.
- Regressione: pianta di riferimento `apartment_2br` (1 piano) e `townhouse_2floor` (2 piani) con probe e golden (tolleranza ±0.5 dB), generati e rivisti con la skill `wavemap-golden`.
- Proptest: geometria, parser CSV, round-trip JSON.
- Test di prestazione `#[ignore]` (release) per il budget di 60 s.
- Test manuali su UI (accessibilità, non-blocco, disclaimer, modalità avanzata) elencati in `test-matrix.md`.
- CI: fmt, clippy `-D warnings`, test su Windows/macOS/Linux.

## Strategia di documentazione

Dopo ogni iterazione aggiornare:
- `docs/iterations/it-XX.md` (sezioni di log e esito);
- `docs/test-matrix.md` (esiti);
- `docs/prompt-log.md` (se sono stati usati prompt significativi);
- `docs/api-notes.md` se cambia un formato dati;
- `docs/architecture.md` se cambia il modello fisico o la struttura.

## Definition of Done

Una iterazione si considera conclusa quando:
- il codice compila su stable senza warning (`clippy -D warnings`) e `cargo fmt --check` passa;
- `cargo test --workspace` passa e i test dell'iterazione hanno esito registrato in `test-matrix.md`;
- la feature è provata a mano nella UI (se ha una parte UI);
- la documentazione minima è aggiornata;
- il codice è stato revisionato (letto e compreso);
- i prompt importanti sono tracciati nel prompt-log;
- il branch è fuso su `develop` con `--no-ff`.
