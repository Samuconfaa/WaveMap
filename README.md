# WaveMap RF

Applicazione desktop in Rust per progettare la pianta di una casa o di un ufficio, posizionare
router Wi-Fi e simulare la copertura con un modello di **ray tracing 2D**. Mostra una heatmap della
potenza ricevuta (dBm), il throughput stimato (Mbps) e le zone morte.

> **Nome provvisorio.** "WaveMap RF" non ha corrispondenze esatte in una ricerca web, ma la
> disponibilità su crates.io e GitHub va verificata prima di pubblicare.

> **Accuratezza.** Il modello è un'approssimazione. Prima della calibrazione l'errore atteso è
> di **5-10 dB** rispetto alle misure reali. Il throughput è una stima basata su tabelle
> approssimate e configurabili. I risultati servono a confrontare scenari (dove mettere il
> router), non a certificare una copertura.

## Overview

- Editor 2D su griglia: muri (con materiale e spessore), stanze, porte (aperte/chiuse) e finestre; più piani; annulla/ripristina.
- Database router versionato (JSON) con voci personalizzabili; più router per progetto.
- Simulazione per piano e per banda (2.4 GHz e 5 GHz): riflessioni (fino a ordine 2), diffrazione UTD con diffrazione multipla, attenuazione dei muri in dB/cm, attenuazione tra piani.
- Risultati: heatmap dBm, throughput Mbps, zone morte sotto soglia, palette adatta ai daltonici.
- Calibrazione da misure reali (CSV) con report dell'errore residuo.
- Export: heatmap PNG, progetto JSON.
- Tutto locale: nessuna chiamata di rete.

Stato: it-01, it-02 e it-03 completate (workspace, modello di dominio e validazione, persistenza e database router); it-04 (editor della pianta) completata e fusa; it-05 (router sulla pianta) completata e fusa (trascinamento da provare a mano); it-06 (percorso diretto, muri, piani, job) completata e fusa (vista di debug da provare a mano); it-07 (riflessioni, metodo delle immagini fino a ordine 2) completata e fusa; it-08 (diffrazione UTD, fino a 3 spigoli in sequenza) completata e fusa; it-09 (prestazioni e degradazione controllata con avviso) completata e fusa; it-10 (heatmap, throughput, zone morte, legenda accessibile, export PNG/JSON: primo flusso completo) completata; sviluppo in corso (vedi `docs/plan.md`).

## Setup

Requisiti:
- Rust **stable** (installare con [rustup](https://rustup.rs)), edition 2024.
- Windows, macOS o Linux. Su Linux servono le librerie di sistema richieste da `eframe`
  (X11/Wayland, OpenGL, xkbcommon): vedere la documentazione di `eframe` per la lista aggiornata
  della propria distribuzione.

```bash
git clone <url-repository>
cd wavemap-rf
git checkout develop
cargo build --workspace
```

## Run

```bash
# build ottimizzata (consigliata: la simulazione è pesante)
cargo run -p wavemap-app --release
```

Test e controlli di qualità:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# test di performance (lenti, ignorati di default)
cargo test --workspace --release -- --ignored
```

## Architettura

Workspace Cargo con tre crate in `src/`:

| Crate | Ruolo |
|---|---|
| `wavemap-core` | Modello dati, geometria, validazione, persistenza JSON con `schema_version`, database router, parsing CSV |
| `wavemap-sim` | Propagazione dietro il trait `PropagationModel`, throughput, zone morte, job con cancellazione, degradazione, calibrazione |
| `wavemap-app` | GUI egui/eframe, stato e storico annulla/ripristina, export PNG, i18n (IT/EN) |

Il modello di propagazione è sostituibile: la UI dipende solo dal trait. Dettagli in
`docs/architecture.md`.

## Struttura del repository

```
ProjectRoot/
├─ CLAUDE.md              regole per gli agenti AI (strategia Git, commit, qualità)
├─ README.md
├─ Cargo.toml             workspace (creato in it-01)
├─ docs/
│  ├─ spec.md             requisiti, user story, edge case, MVP
│  ├─ plan.md             roadmap iterazioni, milestone, rischi, skill
│  ├─ architecture.md     stack, modello fisico, flussi, decisioni
│  ├─ test-matrix.md      casi di test ed esiti
│  ├─ prompt-log.md       decisioni AI e prompt rilevanti
│  ├─ api-notes.md        formati dati locali (JSON router, CSV, progetto)
│  └─ iterations/it-01.md ... it-13.md
└─ src/
   ├─ wavemap-core/
   ├─ wavemap-sim/
   └─ wavemap-app/
```

## Flusso di lavoro Git

`main` contiene solo release stabili; si sviluppa su `develop`; ogni iterazione ha un branch
`it-XX-<slug>` fuso su `develop` con `--no-ff`. Commit nel formato `tipo(scope): descrizione`.
Regole complete in `CLAUDE.md`.

## Documentazione

Partire da `docs/spec.md`, poi `docs/plan.md` e il file dell'iterazione corrente in `docs/iterations/`.

## Licenza

MIT OR Apache-2.0. Implementazione originale: nessun codice copyleft viene riutilizzato.
