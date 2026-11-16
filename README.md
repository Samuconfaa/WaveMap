# WaveMap RF

Applicazione desktop in Rust per progettare la pianta di una casa o di un ufficio, posizionare
router Wi-Fi e simulare la copertura con un modello di **ray tracing 2D**. Mostra una heatmap della
potenza ricevuta (dBm), il throughput stimato (Mbps) e le zone morte.

> **Nome.** "WaveMap RF" non ha corrispondenze esatte su GitHub e il nome `wavemap-rf` è
> libero su crates.io (verifica del 16 nov 2026). Il nome base "wavemap" è però usato da altri
> progetti (per esempio una libreria di mappatura 3D per robotica): WaveMap RF è distribuito solo
> tramite le release GitHub e non è pubblicato su crates.io.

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

Stato: **versione 0.1.0**, prima release (13 iterazioni completate, vedi `docs/plan.md` e `CHANGELOG.md`).

## Installazione

Scaricare l'archivio del proprio sistema dalla pagina
[Releases](https://github.com/Samuconfaa/WaveMap/releases) e verificarne il checksum:

| Sistema | Archivio |
|---|---|
| Windows (x86_64) | `wavemap-rf-0.1.0-x86_64-pc-windows-msvc.zip` |
| macOS Apple Silicon | `wavemap-rf-0.1.0-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `wavemap-rf-0.1.0-x86_64-apple-darwin.tar.gz` |
| Linux (x86_64) | `wavemap-rf-0.1.0-x86_64-unknown-linux-gnu.tar.gz` |

```bash
# Linux
sha256sum -c wavemap-rf-0.1.0-x86_64-unknown-linux-gnu.tar.gz.sha256
```

```bash
# macOS
shasum -a 256 -c wavemap-rf-0.1.0-aarch64-apple-darwin.tar.gz.sha256
```

```powershell
# Windows: confrontare con il contenuto del file .sha256
Get-FileHash wavemap-rf-0.1.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256
```

Estrarre l'archivio e avviare `wavemap-rf` (`wavemap-rf.exe` su Windows). Non serve
installazione: l'archivio contiene l'eseguibile, le licenze, questo file, `CHANGELOG.md` e `docs/`.

Gli eseguibili **non sono firmati**:
- **macOS**: al primo avvio Gatekeeper blocca il programma. Aprirlo con clic destro → *Apri*,
  oppure rimuovere la quarantena: `xattr -d com.apple.quarantine wavemap-rf`.
- **Windows**: SmartScreen può mostrare "Windows ha protetto il PC": *Ulteriori informazioni* →
  *Esegui comunque*.
- **Linux**: servono le librerie grafiche di sistema (X11 o Wayland, OpenGL, xkbcommon), presenti
  in una normale installazione desktop.

## Lingua, tema, colori

- **Lingua** (italiano / inglese) e **tema** (come il sistema / chiaro / scuro): menu *Vista*. La scelta resta salvata.
- **Colori del segnale**: *Fissi* (−90…−20 dBm, uguali in ogni simulazione, per confrontare) oppure *Adattati* (coprono
  solo i valori della pianta e mostrano le piccole differenze; la legenda indica la scala).
- La "velocità media" è un **massimo teorico** per un dispositivo generico: quella reale è di solito più bassa.

## Limiti noti

- L'errore tipico del modello è di 5-10 dB prima della calibrazione: confrontare scenari, non
  certificare la copertura.
- Simulazione 2D per piano: niente percorsi misti riflessione + diffrazione, niente banda a 6 GHz,
  niente immagine di sfondo della pianta.
- Il throughput deriva da tabelle approssimate e configurabili, non da misure del router.
- Eseguibili non firmati (vedi sopra); nessun installer nativo.
- v0.1.0 è stata provata a mano solo su macOS; su Windows e Linux è verificata dai test
  automatici della CI.

## Compilare dai sorgenti

Requisiti:
- Rust **stable** (installare con [rustup](https://rustup.rs)), edition 2024.
- Windows, macOS o Linux. Su Linux servono le librerie di sistema richieste da `eframe`
  (X11/Wayland, OpenGL, xkbcommon): vedere la documentazione di `eframe` per la lista aggiornata
  della propria distribuzione.

```bash
git clone https://github.com/Samuconfaa/WaveMap.git
cd WaveMap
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
├─ CHANGELOG.md           note di rilascio
├─ Cargo.toml             workspace
├─ .github/workflows/    CI (ci.yml) e archivi di release (release.yml)
├─ scripts/package.sh     impacchetta una build di release in dist/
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

`main` contiene solo release stabili e taggate (`vX.Y.Z`); si sviluppa su `develop`; ogni iterazione ha un branch
`it-XX-<slug>` fuso su `develop` con `--no-ff`. Commit nel formato `tipo(scope): descrizione`.
Il push di un tag `vX.Y.Z` avvia `release.yml`, che compila gli archivi per i tre sistemi e
li pubblica nella release GitHub con i checksum. Regole complete in `CLAUDE.md`.

## Documentazione

Partire da `docs/spec.md`, poi `docs/plan.md` e il file dell'iterazione corrente in `docs/iterations/`.

## Licenza

MIT OR Apache-2.0. Implementazione originale: nessun codice copyleft viene riutilizzato.
