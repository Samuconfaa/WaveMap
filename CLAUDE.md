# CLAUDE.md

Regole operative per gli agenti AI (e gli sviluppatori) che lavorano su WaveMap RF.
Questo file ha priorità su qualsiasi preferenza generica.

## Project context

WaveMap RF è un'applicazione desktop in **Rust** (GUI **egui/eframe**) per modellare la
pianta di una casa o di un ufficio, posizionare uno o più router Wi-Fi e simulare la
propagazione radio con **ray tracing 2D** (riflessioni, diffrazione UTD, perdita nei muri
in dB/cm). Produce heatmap in dBm, throughput stimato in Mbps e zone morte.

- Utente: singolo, uso personale, **non esperto di RF**. La UI nasconde il gergo RF di
  default e mostra i parametri avanzati su richiesta.
- Il modello è un'approssimazione: errore atteso **5-10 dB** prima della calibrazione.
  Questo va dichiarato in UI e nella documentazione. Non nasconderlo mai.
- Nessuna chiamata di rete a runtime. Nessun servizio esterno.
- Piattaforme: Windows, macOS, Linux.
- Documentazione in italiano. Codice, identificatori, messaggi di commit e commenti in inglese.
- Lettura obbligatoria prima di lavorare: `docs/spec.md`, `docs/architecture.md`,
  `docs/plan.md` e il file `docs/iterations/it-XX.md` dell'iterazione corrente.

## Technical preferences

- Toolchain: Rust **stable** (MSRV = ultima stable), edition 2024.
- Workspace Cargo alla radice, crate in `src/`:
  - `wavemap-core`: modello dati, geometria, validazione, persistenza, database router,
    parsing CSV. Nessuna dipendenza da UI o da rayon.
  - `wavemap-sim`: propagazione (dietro il trait `PropagationModel`), throughput, zone
    morte, job/cancellazione, degradazione, calibrazione.
  - `wavemap-app`: GUI egui/eframe, stato applicazione, export, i18n.
- Crate ammessi: `eframe`/`egui`, `serde`, `serde_json`, `csv`, `png`, `rfd`, `rayon`,
  `thiserror`, `anyhow` (solo in `wavemap-app`), `glam`, `directories`, `proptest` (dev).
- Calcolo interno in `f64`; griglie di risultato in `f32`.
- Unità: metri, dB, dBm, GHz. Suffissi obbligatori nei nomi: `_m`, `_cm`, `_db`, `_dbm`, `_ghz`.
- Persistenza: JSON con campo `schema_version`.
- Risultati **deterministici** a parità di input, indipendentemente dal numero di thread.

## Strategia Git

- `main` contiene **solo versioni stabili e taggate** (`vX.Y.Z`). Nessun commit diretto.
- Tutto lo sviluppo avviene su `develop`.
- **Ogni iterazione ha un branch separato**, creato da `develop`:
  `it-XX-<slug>` (esempio: `it-06-pathloss-core`). Lo slug è quello indicato nel file
  dell'iterazione.
- Il merge dell'iterazione su `develop` avviene **sempre con `--no-ff`**:
  `git checkout develop && git merge --no-ff it-XX-<slug>`.
- `main` viene aggiornato **solo da release stabili**: da `develop` (iterazione finale
  completata, CI verde) si fa `git checkout main && git merge --no-ff develop` e si crea
  il tag `vX.Y.Z`.
- Hotfix su `main`: branch `hotfix/<slug>` da `main`, merge `--no-ff` su `main` e su `develop`.
- Non fare force-push su `main` o `develop`. Non riscrivere la storia pubblicata.
- Prima del merge: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` devono passare.

## Convenzioni di commit

Formato: `tipo(scope): descrizione` (imperativo, minuscolo, senza punto finale, max ~72 caratteri).

| Tipo | Uso |
|---|---|
| `feat` | nuove funzionalità |
| `fix` | correzioni di bug |
| `refactor` | modifiche strutturali senza cambi funzionali |
| `docs` | aggiornamenti di documentazione |
| `test` | aggiunta o modifica di test |
| `chore` | manutenzione (CI, dipendenze, tooling) |

Scope ammessi: `core`, `sim`, `app`, `ui`, `calib`, `io`, `export`, `i18n`, `ci`, `docs`.

Esempi:
- `feat(sim): add image-method reflections up to order 2`
- `fix(core): reject walls with zero length`
- `test(sim): add analytic free-space golden at 5 m`
- `docs(plan): update it-07 risks after diffraction spike`

Un commit = una modifica logica. I commit di test possono precedere o seguire quelli di
feature, ma devono stare nello stesso branch di iterazione.

## Rules

- Proporre sempre un piano breve prima di modifiche ampie.
- Limitare ogni iterazione al proprio scope (`docs/iterations/it-XX.md`). Lo scope extra va annotato in "Note per l'iterazione successiva", non implementato.
- Non introdurre nuove crate senza motivazione scritta in `docs/architecture.md` (sezione Dipendenze).
- Nessuna logica di dominio o di simulazione dentro `wavemap-app`: la UI chiama `core` e `sim`.
- Nessuna chiamata di rete a runtime. Nessun `unsafe` (`#![forbid(unsafe_code)]` in tutte le crate).
- Nessun codice o algoritmo copiato da progetti con licenza copyleft (GPL, AGPL, LGPL). L'implementazione è originale; per la UTD e il ray tracing riferirsi alla letteratura pubblicata (Kouyoumjian-Pathak, ITU-R P.2040) e annotare le fonti nei commenti dei moduli.
- Il progetto non deve mai essere lasciato in stato corrotto da una simulazione annullata: la simulazione lavora su uno snapshot immutabile e scrive in un buffer separato.
- Ogni cambiamento di formato JSON incrementa `schema_version` e aggiunge una migrazione con test.
- Non rimuovere codice esistente senza spiegazione.
- Indicare sempre rischi, dipendenze e test suggeriti a fine lavoro.
- Aggiornare la documentazione quando cambia il comportamento.

## Skill usage

Preferire skill a procedure manuali ripetitive. Skill raccomandate per questo progetto
(da creare all'inizio di it-01, vedi `docs/plan.md`):

- `wavemap-iteration`: avvia un'iterazione (legge `docs/iterations/it-XX.md`, crea il branch `it-XX-<slug>`, prepara il task list, a fine lavoro compila le sezioni di log del file di iterazione e prepara il merge `--no-ff`).
- `wavemap-quality-gate`: esegue `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace`, verifica i test dell'iterazione e aggiorna `docs/test-matrix.md`.
- `wavemap-golden`: rigenera e rivede i valori golden dei test di regressione sulla pianta di riferimento, mostrando le differenze in dB prima di accettarle.

Se una procedura viene ripetuta più di due volte in un'iterazione, proporre una nuova skill.

## Documentation policy

Quando una feature significativa viene implementata, aggiornare almeno uno tra:

- `docs/spec.md`
- `docs/plan.md`
- `docs/iterations/it-XX.md` (sezioni di log: file creati/modificati, test, problemi, esito)
- `docs/test-matrix.md` (esiti dei test)

Inoltre:
- `docs/prompt-log.md`: solo prompt realmente significativi, con decisione e motivazione.
- `docs/api-notes.md`: ogni modifica ai formati dati locali (JSON router, CSV calibrazione, schema progetto).
- Ogni modifica al modello fisico aggiorna `docs/architecture.md` e il disclaimer di accuratezza.

## Output format preferred

Per ogni richiesta importante restituire:

1. piano breve;
2. file da creare o modificare;
3. implementazione richiesta;
4. rischi o punti da controllare;
5. test suggeriti (con ID della matrice di test).

## Coding style

- Moduli piccoli con responsabilità chiara; funzioni pure dove possibile.
- Errori con `thiserror` nelle librerie; vietati `unwrap`/`expect` nel codice di libreria (ammessi nei test).
- Errori mai silenziosi: ogni errore raggiunge l'utente con un messaggio comprensibile (italiano/inglese via i18n).
- Calcolo pesante solo fuori dal thread UI. La UI non deve mai bloccarsi.
- Ogni parametro fisico ha un default documentato, un intervallo valido e una validazione.
- Commenti solo dove servono (fonte di una formula, motivo di un'approssimazione).
- Nessuna stringa utente hard-coded nella UI: usare le chiavi i18n.
- Test accanto al codice (`#[cfg(test)]`) per unit test; integrazione e regressione in `tests/`.

## Anti-patterns to avoid

- logica di simulazione o di validazione dentro il codice egui;
- stato condiviso mutabile tra thread UI e worker (usare snapshot immutabili e canali);
- jargon RF nella UI di default (dBm, path loss, UTD) senza spiegazione o modalità avanzata;
- costanti fisiche "magiche" sparse nel codice invece che nelle tabelle configurabili;
- usare `f32` per gli accumuli di potenza (sommare in mW con `f64`);
- risultati dipendenti dall'ordine dei thread;
- raffinare la UI prima che il test analitico del modello corrispondente passi;
- refactoring troppo ampi in una sola iterazione;
- codice non spiegabile dagli autori del progetto.

## Definition of Done (per iterazione)

- il codice compila su stable senza warning (`clippy -D warnings`);
- `cargo fmt --check` e `cargo test --workspace` passano;
- i test dell'iterazione elencati nel file `it-XX.md` sono eseguiti e l'esito è in `docs/test-matrix.md`;
- la documentazione minima è aggiornata (vedi Documentation policy);
- il codice è stato letto e compreso;
- branch di iterazione fuso su `develop` con `--no-ff`.
