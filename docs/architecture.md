# Architettura del progetto

## Obiettivo

Descrivere l'organizzazione tecnica di WaveMap RF, il modello fisico, i pattern adottati e il flusso dei
dati. Il documento è la fonte di verità per le scelte tecniche: ogni cambio di modello o di
dipendenze va riportato qui.

## Pattern architetturale

Architettura a **tre strati** con dipendenze in un solo verso (`app → sim → core`):

- `wavemap-core`: dominio e I/O. Nessuna dipendenza da UI o da rayon. Contiene il modello dati, la geometria, la validazione, la persistenza e il database router.
- `wavemap-sim`: motore di simulazione. Espone il trait `PropagationModel`; l'implementazione di default è `RayTracing2D`. Contiene throughput, zone morte, job (progresso e cancellazione), degradazione e calibrazione.
- `wavemap-app`: GUI egui/eframe in modalità immediata. Mantiene `AppState` (progetto, storico, risultati, preferenze) e orchestra i job. **Nessuna logica di dominio nella UI.**

La sostituibilità del modello (obiettivo secondario) è garantita dal trait: la UI e la calibrazione
dipendono solo da `PropagationModel` e dalle tabelle di parametri.

## Componenti principali

| Componente | Responsabilità |
|---|---|
| `core::model` | `Project`, `Floor`, `Wall`, `Opening`, `Room`, `RouterInstance`, `RouterSpec` |
| `core::geometry` | Predicati 2D (intersezione, distanza punto-segmento, orientamento, area/contenimento poligoni), tolleranza 1 cm |
| `core::rooms` | Rilevamento stanze: grafo planare dei muri (nodi unificati entro 1 cm, T-junction e incroci come nodi), potatura dei rami liberi, attraversamento delle facce; cicli collineari degeneri |
| `core::fixtures` | Piante di riferimento costruite da codice (`apartment_2br`) per i test di tutte le crate |
| `core::materials` | Enum `Material`, tabelle di attenuazione (dB/cm), riflessione (dB), solaio (dB) per banda |
| `core::settings` | `SimSettings`: griglia, sensibilità, soglia zone morte, ordini di riflessione/diffrazione, budget di tempo |
| `core::validation` | `validate_floor` / `validate_project` → elenco di `Issue` (errore/avviso, posizione, messaggio i18n) |
| `core::persistence` | `save_project`/`load_project`: JSON `schema_version`, DTO congelati (`schema_v1`), catena di migrazioni (`migrate`), scrittura atomica, limite 50 MB, controllo di integrità (`Project::check_integrity`) |
| `core::router_db` | `RouterCatalog`: DB incorporato (sola lettura, `data/routers.json`) + DB utente nella cartella di configurazione; voci non valide scartate con avviso |
| `core::preferences` | Preferenze dell'app (lingua, tema, modalità avanzata; schema v2) nella cartella di configurazione |
| `core::measurements` | Parsing e validazione del CSV di calibrazione (crate `csv`): errori per riga con numero e motivo, errori sull'intero file (dimensione, righe, UTF-8, intestazione, vuoto) |
| `sim::scene` | Compila un piano in `Scene`: segmenti con materiale/spessore, aperture, spigoli (wedge), griglia uniforme di accelerazione |
| `sim::pathloss`, `walls`, `interfloor` | Perdita di propagazione, perdita nei muri (dB/cm × obliquità), perdita per solaio |
| `sim::reflections`, `diffraction`, `combine` | Metodo delle immagini, UTD, somma incoerente di potenza e tetto ai raggi |
| `sim::throughput`, `deadzone` | Mapping potenza → Mbps (tabella), maschera zone morte |
| `sim::job`, `degrade` | `JobControl` (cancellazione, progresso), stima del costo e scala di degradazione |
| `sim::calibration` | `objective` (problema per banda, parametri identificabili, box, regolarizzazione), `nelder_mead` (simplesso con proiezione sul box), `report` (split 80/20 con SplitMix64 a seme fisso, statistiche), `calibrate` (multi-start, progresso e annullamento su `JobControl`) |
| `app::state`, `jobs` | `AppState` (progetto, storico a snapshot di profondità 100 con coalescenza per gesto, selezione, flag modificato, cache di stanze e controlli per revisione); thread di lavoro e canali (it-08) |
| `app::ui::*` | `canvas` (trasformazione mondo↔schermo con Y verso l'alto, griglia, disegno a livelli: piano / overlay router e risultati), `tools` (snap, hit-test, macchina a stati, tutto in metri e testato senza UI), `panels::{plan,validation,routers,results,settings,calibration}`, marcatori delle misure sul canvas, `colormap` (scala sequenziale tipo viridis interpolata in OKLab, colori categoriali Okabe-Ito, test con simulazione di discromatopsie), `legend` (disegnata dentro il canvas, così il ritaglio per il PNG la contiene) |
| `app::results`, `app::export` | Viste (dBm / Mbps / router), scale e tacche, immagine della griglia, aree delle zone morte; PNG (screenshot egui ritagliato al canvas; PNG semplice calcolato sulla CPU come riserva) e JSON del risultato (`docs/api-notes.md` §5) |
| `app::calib` | Misure importate, fit su un thread proprio con snapshot del progetto e canale, rilevamento "progetto cambiato" (ignora stanze, soglia e sensibilità), applicazione come un solo passo annullabile (it-11) |
| `app::i18n` | Tabelle IT/EN in JSON, funzione `t(key)` |

## Interfaccia del motore (bozza)

```rust
pub trait PropagationModel: Send + Sync {
    /// Simula un piano per una banda. Non modifica nulla; scrive solo nel risultato.
    fn simulate_floor(&self, scene: &Scene, req: &SimRequest, ctl: &JobControl)
        -> Result<FloorResult, SimError>;
    /// Potenza in un singolo punto (usata dalla calibrazione e dai test).
    fn received_power_dbm(&self, scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> f64;
}
```

> **it-06.** La firma reale di `received_power_dbm` ha in più l'indice del router (`router`, posizione in
> `SimRequest::routers`): la potenza del miglior server è il massimo su tutti i router, quindi il punto
> singolo serve per router (calibrazione e test). `SimRequest::from_project` congela il progetto in
> uno snapshot e precalcola, per router, la perdita dei solai verso il piano simulato.

`SimRequest` contiene: snapshot dei router, banda, tabelle (attenuazione, riflessione, solaio),
esponente `n`, livello di qualità (ordini, risoluzione), sensibilità. La `Scene` **non dipende dalle
tabelle**: i muri conservano l'identificatore del materiale, così la calibrazione ricalcola i valori senza
ricompilare la scena.

## Navigazione (UI)

Finestra singola. Barra dei menu (File, Modifica, Vista, Aiuto), selettore di modalità (Piano / Router /
Risultati / Calibrazione), selettore di piano e di banda sempre visibili. Il canvas centrale mantiene pan e
zoom tra le modalità. Pannello laterale sinistro: strumenti/proprietà. Pannello destro: validazione,
risultati, legenda. Barra di stato: progresso, avvisi, livello di degradazione. Interruttore globale
"Modalità avanzata" per i parametri RF.

## Flusso dati tipico (simulazione)

```mermaid
sequenceDiagram
    participant U as Utente
    participant UI as UI (egui)
    participant ST as AppState
    participant JM as JobManager
    participant W as Worker (thread + rayon pool)
    participant SIM as PropagationModel

    U->>UI: Clic su "Simula"
    UI->>ST: richiedi simulazione(piano, banda)
    ST->>ST: validate_project() (errori → stop, mostra pannello)
    ST->>JM: start(Arc<Snapshot>, SimRequest)
    JM->>W: spawn
    W->>SIM: compile Scene + stima costo (degrade)
    SIM-->>JM: livello scelto (+ avviso se degradato)
    W->>SIM: simulate_floor(scene, req, ctl)
    loop per riga di celle
        SIM->>SIM: calcolo raggi, somma potenza
        SIM-->>JM: progresso (AtomicU64)
        SIM->>SIM: controllo ctl.is_cancelled()
    end
    SIM-->>W: FloorResult (buffer separato)
    W-->>JM: Done(result) | Cancelled | Failed(err)
    JM-->>ST: commit risultato (solo se Done)
    ST-->>UI: repaint
    UI-->>U: heatmap, throughput, zone morte
```

## Stato della simulazione nella UI

`SimState`: `Idle`, `Validating`, `Estimating`, `Running { progress, level }`, `Cancelling`,
`Done { stale: bool }`, `Cancelled`, `Failed(msg)`.

- Il progetto è passato al worker come **snapshot immutabile** (`Arc`). L'utente può continuare a modificare la pianta; i risultati vengono marcati `stale` e la UI mostra un avviso (mappa sbiadita, riga nel pannello e nella legenda).
- Implementazione (it-10): `app::jobs::SimRunner` tiene **un risultato per (piano, banda)**. Un risultato è `stale` quando cambia ciò da cui dipende il calcolo: il piano simulato (senza i nomi delle stanze) e la `SimRequest` (router di tutti i piani, solai, tabelle, impostazioni) con **sensibilità e soglia delle zone morte neutralizzate**, perché quelle cambiano solo la lettura del risultato. Il confronto si rifà solo quando cambia la revisione del progetto. Throughput, zone morte e statistiche si ricalcolano dal risultato salvato (cache per soglia, sensibilità e tabella), mai rieseguendo la simulazione (T36).
- Annullamento: `AtomicBool` controllato a ogni riga di celle; il risultato parziale è scartato. Il progetto non è mai toccato dal worker.
- Frame budget: la UI richiede repaint a intervalli (≈ 10 Hz) durante la simulazione; il thread pool di rayon usa `n_cores − 1` thread (minimo 1) per lasciare spazio al thread UI.

## Modello fisico

> **Accuratezza.** Il modello è un'approssimazione. L'errore atteso prima della calibrazione è di
> 5-10 dB. Tutte le semplificazioni sotto sono volute e vanno mantenute allineate al disclaimer mostrato in UI.

### Geometria e unità
Coordinate in metri, asse Y verso l'alto nel modello (la UI lo capovolge). Ricevitore a 1.0 m (configurabile)
e router all'altezza indicata; la distanza usata nelle formule è **3D** (differenza di quota inclusa), mentre le
intersezioni con i muri sono calcolate in 2D.

### Perdita di propagazione
`PL(d) = PL(d0) + 10·n·log10(d/d0)` con `d0 = 1 m`, `PL(d0) = FSPL(1 m, f)` e `n` esponente per banda
(default 2.0, calibrabile, intervallo 1.5-4.0). Frequenze di banda: 2.45 GHz e 5.50 GHz (configurabili).
`FSPL(1 m)` ≈ 40.2 dB a 2.45 GHz e ≈ 47.3 dB a 5.50 GHz.

Sotto 1 m la perdita è mantenuta al valore di 1 m (`MIN_DISTANCE_M`): il modello di campo lontano non vale
più vicino, e `log10(0)` non è definito.

### Potenza ricevuta
`P_rx = P_tx + G_tx(θ) + G_rx − PL − Σ L_muri − L_solai` con `G_rx = 0 dBi` (client generico, configurabile).
Esempio di verifica (T14): TX 20 dBm, G 3 dBi, 5 m, 2.45 GHz, `n = 2`: `P_rx ≈ −31.2 dBm`.

### Diagramma d'antenna (it-06)
Omnidirezionale: 0 dB. Settoriale (`Directional`): `g(Δ) = max(−12·(Δ/larghezza)², −front_to_back)` con `Δ` angolo tra la
direzione del ricevitore e l'orientamento del router (−3 dB a metà larghezza di fascio, definizione di mezza
potenza). Gaussiana semplificata scelta per v1; non riproduce lobi laterali.

### Perdita nei muri
Per ogni attraversamento di un muro: `L = a[materiale, banda] · spessore_cm / max(|cos θ|, 0.2)`, dove `θ`
è l'angolo tra il raggio e la normale del muro (l'obliquità allunga il percorso nel materiale; il limite
0.2 evita valori irrealistici ai raggi radenti). Un ricevitore (o un router) esattamente su un muro non lo attraversa; i segmenti sono semiaperti `[a, b)`, quindi un
raggio che passa dal giunto tra due pezzi dello stesso muro è contato una volta sola. Se l'attraversamento cade in un'**apertura**, si usa il materiale
e lo spessore dell'apertura; una **porta aperta** non attenua (il muro è spezzato in due segmenti con
estremità libere, che diventano spigoli per la diffrazione).

Valori di default (indicativi, da validare con la calibrazione; riferimento di consultazione: ITU-R P.2040):

| Materiale | Spessore default | dB/cm 2.4 GHz | dB/cm 5 GHz | Riflessione (dB) | Solaio (dB, 2.4 / 5) |
|---|---|---|---|---|---|
| Cartongesso | 10 cm | 0.30 | 0.40 | 10 | 4 / 6 |
| Mattone | 12 cm | 0.70 | 1.00 | 8 | 12 / 16 |
| Cemento armato | 20 cm | 1.00 | 1.40 | 6 | 18 / 24 |
| Vetro | 1 cm | 3.00 | 4.00 | 8 | 8 / 12 |
| Legno | 4 cm | 0.40 | 0.60 | 10 | 6 / 9 |

### Riflessioni (metodo delle immagini)
Fino a ordine `R` (default 2, `SimSettings::max_reflection_order`, 0 = solo percorso diretto). Per ogni router si
generano una sola volta le immagini speculari rispetto ai segmenti della scena (`sim::reflections::ImageSet`); per
ogni ricevitore si valida il percorso a ritroso: la retta ricevitore → immagine deve attraversare il segmento
riflettente (semi-aperto `[a, b)`, lato corretto), e per l'ordine 2 la retta dal secondo punto alla prima immagine
deve attraversare il primo segmento. Ogni riflessione applica la perdita di riflessione del materiale (tabella,
dB piatti, indipendenti dall'angolo). Le tratte attraversano gli altri muri con la perdita di trasmissione normale.
Si riflette su ogni segmento della scena: finestre e porte chiuse riflettono con il materiale dell'apertura (non con
quello del muro); un varco di porta aperta non riflette. Si scartano le coppie di segmenti collineari consecutive.
`Path` è una polilinea di vertici (router, punti di riflessione, ricevitore) con perdita extra: la stessa struttura
ospiterà i percorsi diffratti (it-08). La potenza di un raggio usa la lunghezza totale del percorso per la perdita di
distanza e la direzione della prima tratta per il pattern d'antenna.

### Diffrazione (UTD con diffrazione multipla)
Gli spigoli (`scene::Wedge`) si ricavano dai nodi della pianta: per ogni nodo si ordinano le direzioni dei segmenti
che vi arrivano (più le due direzioni di un muro che passa per il nodo senza esservi tagliato, il giunto a T) e ogni
settore libero più ampio di 180° diventa un cuneo con angolo esterno `n·π`. Un'estremità libera (anche lo stipite
di una porta aperta) è un semipiano (`n = 2`); l'angolo esterno di due muri a `α` ha `n = (2π − α)/π`; angoli interni,
giunti a T e giunti diritti non diffrangono.

Coefficiente di Kouyoumjian-Pathak in 2D (incidenza normale allo spigolo): somma dei quattro termini
`cot((π ± β)/2n) · F(kL·a±(β))` con `β = φ ∓ φ'` e `L = s·s'/(s + s')`. La funzione di transizione `F(X)` è calcolata
a tratti in forma chiusa: serie di potenze dell'integrale di Fresnel per `X < 12`, sviluppo asintotico oltre (errore
< 1e-4, verificato contro una quadratura indipendente). Ai confini d'ombra e di riflessione si usa la forma limite
`cot·F → ± n·√(2πkL)·e^{jπ/4}` invece del rapporto `∞·0`. La polarizzazione è mediata in potenza:
`|D|² = (|S₁|² + |S₂|²)/(8π n² k)`, dove `S₁`, `S₂` sono le somme dei termini per `φ − φ'` e `φ + φ'`.

Perdita di uno spigolo rispetto allo spazio libero sull'intera lunghezza del percorso:
`L_diff = −10·log10(|D|² · (S + s)/(S·s))`, con `S` la lunghezza percorsa prima dello spigolo e `s` la tratta successiva;
il prodotto su più spigoli dà un unico fattore di divergenza sferico. Al confine d'ombra di un semipiano vale
≈ 6 dB (metà del campo), continuo attraversando il confine (T20). Il raggio diffratto entra nella stessa formula dei
raggi diretti e riflessi (`Path` con `PathKind::Diffraction(n)`, perdita in `extra_loss_db`), con la perdita di
trasmissione dei muri attraversati dalle tratte.

Ricerca dei percorsi (`diffraction::DiffractionGraph`): il grafo spigolo → spigolo (ognuno nel settore esterno
dell'altro) si calcola una volta per scena; per ogni ricevitore una visita in profondità (spigoli in ordine di
indice, nessuno spigolo ripetuto) costruisce le catene `router → spigolo₁ → … → spigolo_D → ricevitore` fino a
`D` diffrazioni (`SimSettings::max_diffraction_order`, default 2, intervallo 0-3). Una catena si abbandona appena il
limite superiore della sua potenza (distanza percorsa, muri e diffrazioni già accumulati) scende sotto −110 dBm:
le perdite crescono soltanto, quindi la potatura non perde raggi validi.

Semplificazioni dichiarate:
- facce del cuneo perfettamente conduttrici e di spessore nullo (si diffrange sulla linea mediana del muro);
- polarizzazione mediata in potenza;
- per più spigoli l'onda incidente sullo spigolo `i` è trattata come sferica dal router (`S` = lunghezza cumulata),
  euristica comune nei ray tracer;
- la perdita di uno spigolo non è mai negativa (un raggio diffratto non supera lo spazio libero);
- **nessun percorso misto** riflessione+diffrazione in v1 (D8);
- le tratte non sono escluse dai muri: li attraversano pagando la perdita di trasmissione.
- conseguenza visibile: la potenza **totale** ha un gradino sul confine d'ombra di uno spigolo. Il raggio diretto
  non si annulla nell'ombra ma attraversa il muro con la sua perdita di trasmissione, e la somma è incoerente, quindi
  la compensazione esatta dell'UTD (campo geometrico + diffratto) non avviene; il solo raggio diffratto è continuo
  (T20). Lo stesso vale per i confini delle riflessioni, perché non ci sono percorsi misti (D8).

Fonti: R. G. Kouyoumjian, P. H. Pathak, Proc. IEEE 62(11), 1974; ITU-R P.2040. Implementazione originale.

### Combinazione dei raggi
Somma **incoerente** delle potenze in mW (in `f64`), nessun fading veloce, nell'ordine diretto → riflessi → diffratti. Si scartano i raggi sotto −110 dBm (diretto compreso: senza raggi sopra soglia la cella vale −200 dBm) e si
tengono al massimo i 64 più forti per cella e per router (`combine::combine_rays`). L'ordine di somma è fisso (per tipo e per indice) per garantire il
determinismo.

### Più router e più piani
- **Miglior server**: per cella si prende il router con la potenza maggiore e si registra l'indice del router.
- **Tra piani**: per un ricevitore su un piano diverso dal router, la sorgente viene proiettata sul piano del ricevitore e i raggi 2D usano i muri del piano del ricevitore. Il solaio appartiene al piano che sta sopra (`Floor::slab_material` = solaio *sotto* quel piano): da A a B si attraversano i solai dei piani con quota in `(quota(A), quota(B)]`, in entrambe le direzioni. Si aggiunge `L_solai = Σ (perdita del solaio attraversato)` (materiale del solaio per piano, per banda) e si usa la distanza 3D. È un'approssimazione grossolana (errore maggiore del caso stesso piano).

### Throughput
`Mbps = streams × rate_per_stream(standard, larghezza, MCS) × efficienza_MAC` con MCS scelto dalla tabella di
soglie di RSSI (implementazione in `sim::throughput`, tabella in `core::throughput_table`, parte del progetto da schema v2;
valori verificati in it-10, vedi `docs/api-notes.md` §4). Default (scelta dell'utente): larghezza **40 MHz a 2.4 GHz** e **160 MHz a 5 GHz**; `streams` = antenne del
router, limitato dal massimo dello standard (n: 4, ac: 8, ax: 8, be: 16). Regole di coerenza: la larghezza effettiva è
`min(configurata, massimo dello standard/banda)`; a 2.4 GHz uno standard `ac` si comporta come `n`; le soglie di RSSI per MCS
si scalano di `+10·log10(larghezza/20 MHz)` dB; la soglia effettiva di connessione è
`max(sensibilità configurata, soglia MCS0 alla larghezza)`. Sotto soglia il throughput è 0. La stima è
**ottimistica** (massimo teorico per client generico) e la UI lo dice. Tabella completa in `docs/api-notes.md`.

### Calibrazione
Per banda: parametri `θ = [n, a_drywall, a_brick, a_concrete, a_glass, a_wood, (L_solaio)]`. Si ottimizzano solo i
parametri **identificabili** (materiali effettivamente attraversati dalle tratte dirette verso le misure); gli altri restano al default.
Obiettivo: `RMSE(addestramento) + λ·Σ((θ−θ0)/σ)²` con `σ_n = 0.5`, `σ_a = 50%·θ0`, `λ` default 1.0 normalizzato per `N`. Nelder-Mead
con vincoli di box (proiezione), 5 partenze deterministiche (default + 4 perturbazioni con seme fisso), massimo 2000 valutazioni.
Split deterministico 80/20 (mescolamento con seme fisso). Valutazione per punti (`received_power_dbm`) senza simulare la griglia.
Report: RMSE, MAE, bias, massimo errore assoluto, prima e dopo, su addestramento e validazione.

> **it-11 (implementazione).** Parametri per banda: `n` e i materiali attraversati dalla tratta diretta da almeno un router
> (anche proiettato da un altro piano) a una misura di addestramento; il solaio non è calibrato. Box: `n ∈ [1.5, 4.0]`,
> attenuazione `∈ [0.1·θ0, max(5·θ0, 0.5)]` dB/cm (al più 100). Ogni valutazione ricompila solo la richiesta (tabelle) e
> calcola la potenza del miglior server nei punti con `RayTracing2D::best_power_at`, che prepara immagini e catene di
> diffrazione una volta per valutazione (la potatura delle catene dipende dall'attenuazione). Le previsioni sono limitate
> in basso a −110 dBm: un punto irraggiungibile peserebbe centinaia di dB. Partenze: i valori del progetto più 4 perturbazioni
> uniformi di ±25% della larghezza del box (SplitMix64, seme fisso per banda); 400 valutazioni per partenza; vince la
> partenza con obiettivo strettamente minore (a parità, la prima). Split: `round(0.2·N)` misure di validazione, almeno 1.
> Con meno di 10 misure la banda non è calibrata. Tempo misurato: 146 misure su due bande in 0.9 s (release, M4).
> Applicare scrive esponente e attenuazioni nel progetto (nessun cambio di schema) come un passo di annulla.
> Ripetere la calibrazione dopo averla applicata riparte dai nuovi valori, e la regolarizzazione tira verso di essi:
> il pannello avvisa quando le misure di controllo non migliorano.

### Degradazione controllata

Stima del costo con una sonda su 64 celle campione (reticolo 8×8 di centri cella, stessa pool rayon) e scelta del primo livello con tempo previsto ≤ 80% del budget
(`SimSettings::time_budget_s`, default 60 s). La stima è `t_preparazione + t_64_celle × celle/64`: la preparazione (immagini, catene di
diffrazione per router) si misura a parte perché non scala con la griglia. I livelli sono **tetti** sulle impostazioni dell'utente
(non alzano mai un ordine né raffinano la griglia); L0 è la configurazione così com'è, e i livelli che non cambiano nulla per quella
configurazione vengono saltati (né sondati né usati per un riavvio).

| Livello | Riflessioni R | Diffrazioni D | Risoluzione |
|---|---|---|---|
| L0 | configurata (default 2) | configurata (default 2) | configurata (0.25 m) |
| L1 | 2 | 1 | configurata |
| L2 | 1 | 1 | configurata |
| L3 | 1 | 1 | ×2 |
| L4 | 1 | 0 | ×2 |
| L5 | 0 | 0 | ×4 (max 1.0 m) |

Se dopo il 10% di avanzamento la proiezione supera il budget, il job si ferma e riparte al livello successivo (massimo 2 riavvii). La proiezione è
`t_prima_delle_righe + t_righe × righe_totali/righe_fatte` e si controlla a ogni riga tra il 10% e il 50%: oltre la metà finire costa meno che
ripartire. Il budget vale per ogni tentativo. Se anche L5 supera il budget, la simulazione continua con avviso e l'utente può annullare.
La risoluzione ridotta si mostra con interpolazione bilineare (filtro della texture) solo in visualizzazione: i valori delle celle non cambiano.
L'utente è sempre informato del livello usato: barra di avanzamento durante il calcolo ("qualità ridotta, livello N", riavvii), barra di stato
a fine calcolo con i soli parametri cambiati ("risoluzione ridotta a 0.5 m, diffrazione limitata a 1") e il suggerimento per tornare alla
qualità piena. Il pannello risultati arriva in it-10.

**Determinismo.** A parità di livello il risultato è deterministico (indipendente dai thread). La *scelta* del livello dipende dalla
velocità della macchina: con il budget attivo due computer diversi possono produrre livelli diversi. Il livello usato è sempre dichiarato.

**Misure (it-09, Apple M4 10 core, release, 9 thread di calcolo).**

| Piano | Celle | R=2 D=2 prima di it-09 | R=2 D=2 dopo | Livello scelto (60 s) |
|---|---|---|---|---|
| Riferimento 150 m² (`reference_150m2`, 2 router, 0.25 m) | 2 400 | 23 ms | 10–15 ms | L0 |
| Ufficio 2000 m² (`office_2000m2`, 4 router, 359 segmenti, 146 spigoli) a 1 m | 2 000 | 28.7 s | 1.6 s | — |
| Ufficio 2000 m² a 0.25 m | 32 000 | ≈ 460 s (stima) | 23.6 s | L0 (D=2); L1 se D=3 (9.5 s) |

Ottimizzazioni (risultati identici bit a bit a prima, verificato con hash delle griglie):
1. **Catene di diffrazione per router** (`diffraction::ChainSet`): primo tratto, tratti tra spigoli, perdite agli spigoli intermedi e
   perdite nei muri non dipendono dal ricevitore e si calcolano una volta per router; per cella restano l'ultimo tratto (perdita nei muri
   in cache per spigolo, condivisa tra i router) e l'ultimo coefficiente. D=2 sull'ufficio: 13.6 → 1.05 ms/cella.
2. **Potatura del fascio per le riflessioni di ordine 2** (`reflections::in_beam`): un'immagine (i, j) si tiene solo se il segmento j
   interseca la regione oltre il segmento i dentro l'angolo che i sottende dalla prima immagine (test conservativo). R=2: 0.53 → 0.18 ms/cella.
3. **Potatura prima del coefficiente UTD e niente doppio calcolo dei muri**: una catena si scarta appena la perdita nei muri la rende troppo
   debole, prima di calcolare `F`; la perdita nei muri dei raggi diffratti viene dalla ricerca (non si ricalcola); buffer riusati per riga.

Con D=3 su piani molto partizionati la preparazione delle catene cresce molto (picco ≈ 235 MB sull'ufficio); il livello L1 riporta D a 1.

## Persistenza e formati

| Dato | Tecnologia | Struttura |
|---|---|---|
| Progetto | JSON (`.wmap.json`), `schema_version` intero | Piani, muri, aperture, router (con snapshot delle specifiche), impostazioni, tabelle |
| DB router incorporato | JSON (`include_str!`), `db_version` | Elenco `RouterSpec` |
| DB router utente | JSON nella cartella di configurazione (`directories`) | Come sopra |
| Preferenze | JSON nella cartella di configurazione | Lingua, tema, modalità avanzata (schema v2, `docs/api-notes.md`) |
| Misure | CSV `x,y,floor,dbm,band` | Solo input |
| Export | PNG, JSON | Scritti nel percorso scelto |

Salvataggio atomico: scrittura su file temporaneo nella stessa cartella, `fsync`, rinomina. Caricamento: se `schema_version`
è minore si applicano le migrazioni in catena; se maggiore si rifiuta con messaggio (versione richiesta/supportata). Ogni
migrazione ha un test con un file fixture. Formati dettagliati in `docs/api-notes.md`.

## Gestione errori

- Librerie: `thiserror` con enum per dominio (`ValidationError`, `PersistError`, `SimError`, `CsvError`). Niente `unwrap`/`expect` nel codice di libreria.
- App: `anyhow` solo ai confini; ogni errore diventa un messaggio i18n visibile (toast o pannello), mai solo su stderr.
- Piani non validi: `validate_project` impedisce l'avvio della simulazione (errori) o la segnala (avvisi).
- Parametri non validi (NaN, negativi, non monotoni): rifiutati in fase di caricamento/modifica con messaggio.
- Cancellazione e fallimenti: il risultato parziale è scartato; lo stato del progetto non cambia.
- Simulazione senza router (EC-14): `SimRunner::start` restituisce `NoRouters` senza avviare il job (it-12).
- Dialogo d'errore: messaggio tradotto; il dettaglio tecnico (testo inglese del tipo d'errore) compare in piccolo solo
  quando aggiunge informazione (parametro non valido, numero di celle, errore del sistema operativo o del lettore CSV).
- Ogni messaggio d'errore indica cosa fare (it-12), nominando il pannello quando serve ("parametri avanzati").

## Dipendenze (giustificazione)

| Crate | Motivo | Alternative scartate |
|---|---|---|
| `eframe`/`egui` | GUI richiesta dal progetto; multipiattaforma; modalità immediata adatta a canvas 2D. Feature attive (it-01): `default_fonts`, `glow`, `wayland`, `x11` (backend glow, niente `wgpu`: meno dipendenze) | — |
| `serde`, `serde_json` | Formati JSON versionati. Feature `float_roundtrip` obbligatoria (it-03): senza, il parser di default può sbagliare di 1 ULP e il round-trip non è identico (trovato da E15) | Formati binari (non leggibili/diffabili) |
| `csv` | Parsing robusto del CSV di misure | Parser manuale (fragile) |
| `png` | Scrittura PNG minimale (**it-10**, versione 0.18, solo in `wavemap-app`: export della mappa; già presente nel grafo delle dipendenze di eframe) | `image` (più pesante, non serve) |
| `rfd` | Dialoghi file nativi (**it-04**, versione 0.17, feature `xdg-portal` su Linux per non richiedere GTK; chiamate sincrone sul thread UI, accettabile perché il dialogo è modale) | Dialoghi egui custom |
| `rayon` | Parallelismo data-parallel semplice (**it-06**, solo in `wavemap-sim`; una pool dedicata per job con `n−1` thread, righe della griglia indipendenti) | Thread manuali |
| `thiserror`, `anyhow` | Errori tipizzati / ai confini | Enum scritti a mano |
| `glam` | Vettori 2D/3D `f64` leggeri, nessuna numerica pesante | `nalgebra` (più pesante), `geo` (dipendenza grande, non serve) |
| `directories` | Percorso corretto della cartella di configurazione su 3 OS (aggiunta rispetto all'elenco iniziale; **confermata in it-03**: usata per DB router utente e preferenze, versione 6) | Percorso hardcoded o variabili d'ambiente (non portabile) |
| `proptest` (dev) | Test property-based per geometria e parser | Test casuali ad hoc |

Nessuna crate di ottimizzazione: Nelder-Mead è implementato in proprio (pochi parametri, nessuna dipendenza,
implementazione originale). Nessun codice copyleft.

## Decisioni tecniche

| ID | Decisione | Motivo |
|---|---|---|
| D1 | Workspace con 3 crate | Separa dominio, motore e UI; il motore è testabile senza GUI |
| D2 | Trait `PropagationModel` | Sostituibilità del modello (obiettivo secondario) |
| D3 | `Scene` indipendente dalle tabelle | La calibrazione cambia i valori senza ricompilare la geometria |
| D4 | Snapshot immutabile al worker | Annullamento sicuro, progetto mai corrotto |
| D5 | Undo/redo a snapshot (profondità 100, coalescenza dei trascinamenti) | Le piante sono piccole; evita un sistema di comandi complesso |
| D6 | Somma incoerente di potenze | Niente fading veloce; risultati stabili e confrontabili |
| D7 | Dead zone calcolata dal dBm salvato | La soglia cambia senza rieseguire la simulazione |
| D8 | Nessun percorso misto riflessione+diffrazione in v1 | Contenere costo e complessità; documentato |
| D9 | Tra piani: termine additivo + sorgente proiettata | Nessun raggio 3D; approssimazione dichiarata |
| D10 | Export PNG via screenshot egui + ritaglio, con export CPU di riserva | "Vista e legenda correnti" senza scrivere un renderer di testo |
| D11 | Determinismo | Ordine di somma fisso; parallelismo per righe di celle con ogni cella sequenziale |
| D12 | Degradazione automatica con avviso | Requisito di budget di 60 s senza bloccare l'utente |
| D13 | Rooms derivate da cicli chiusi di muri | Evita doppia fonte di verità tra muri e stanze |
| D14 | Estensione della griglia = bounding box dei muri + 1 m | Mostra anche un margine esterno |
| D15 | `Room` = nome + punto seme; la geometria è sempre derivata (`core::rooms`) | Attua D13. Limite noto: un gruppo di muri isolato dentro una stanza (isola) non viene sottratto all'area della stanza |
| D16 | Router "dentro un muro" se distanza dalla mediana < spessore/2; "fuori pianta" se fuori dal riquadro dei muri del piano; stanza degenere se area < 0,25 m² o ciclo di muri collineari | Soglie della validazione (it-02), costanti in `core::validation` |
| D17 | File di progetto = DTO `schema_v1` separati dai tipi di dominio, tabelle come mappe per nome di materiale, enum `snake_case` | Il formato su disco non cambia se si rinominano campi del dominio; ordine interno delle tabelle non esposto |
| D18 | Caricamento = dimensione → parse → migrazione in memoria → DTO → dominio → `check_integrity`; salvataggio rifiuta progetti non integri | `serde_json` scrive NaN come `null` senza errore: va bloccato prima |
| D19 | DB router: voce = `RouterEntry` (guadagno unico, larghezze di canale opzionali con default 40/160 MHz, pattern omni); il progetto conserva `RouterSpec` completo; DB utente non sovrascrive id incorporati; se il DB utente è illeggibile non viene mai riscritto | Evita perdita dati dell'utente; l'app parte comunque con i router incorporati |
| D20 | Storico a snapshot interi del `Project` (profondità 100); coalescenza per chiave: modifiche consecutive con la stessa chiave (trascinamento di un estremo o di un campo numerico, digitazione di un nome) sono un solo passo, chiuso quando il puntatore è rilasciato e nessun campo ha il focus | Semplice e corretto; i progetti sono piccoli. Il flag "modificato" è `project != salvato`, quindi annullare fino allo stato salvato lo azzera |
| D21 | Le operazioni di rimozione (`remove_wall/opening/room/floor`) stanno in `core`, che mantiene l'integrità (rimuovere un muro toglie le sue aperture, rimuovere un piano toglie i suoi router); la UI non tocca i vettori direttamente per cancellare | Nessuna logica di dominio nella UI |
| D22 | Stanze: la geometria resta derivata (D13). Un clic in una stanza rilevata senza nome la seleziona come "stanza senza nome"; il nome si assegna con un pulsante, che crea un `Room` con il punto cliccato come seme | Nessuna stanza viene creata da un semplice clic di selezione |
| D23 | Router: la voce di catalogo viene copiata nell'istanza (snapshot); i router si agganciano solo alla griglia (mai agli estremi dei muri, per non finire dentro un muro). Il pattern settoriale è una proprietà dell'istanza, modificabile solo in modalità avanzata (flag di sessione) | Il progetto non dipende dal catalogo dell'utente; i parametri RF restano nascosti di default |

| D24 | Risultati per (piano, banda) in memoria; throughput, zone morte e statistiche derivati dal risultato salvato; legenda dentro il canvas | Cambiare soglia, sensibilità o tabella non costa una simulazione; un ritaglio del canvas basta per un PNG con legenda |
| D25 | Scala dei dBm fissa (−90…−30 dBm; **sostituita da D35** in it-15), scala dei Mbps da 0 alla prima tacca sopra il massimo | Colori confrontabili tra simulazioni per la potenza; per i Mbps il massimo dipende troppo da standard e larghezza per una scala fissa |
| D26 | Schema del progetto v2 con `tables.throughput`; il modulo `schema` descrive solo l'ultima versione, le precedenti passano dalle migrazioni JSON | Evita di duplicare tutti i DTO a ogni versione |
| D27 | Calibrazione applicata alle tabelle esistenti (esponente in `settings`, attenuazioni in `tables.attenuation`), senza sezione `calibration` nel file | Nessun cambio di schema; il report non si salva (si ricalcola dal CSV), la sezione arriverà se servirà (non servita in it-12) |
| D28 | Generatore pseudo-casuale proprio (SplitMix64) per split e partenze | Determinismo garantito e nessuna crate `rand` per due usi |
| D29 | Golden letti dalla griglia completa (`simulate_floor` + `power_at`), non da `best_power_at` | Coprono tutta la catena usata dall'utente, griglia compresa; arrotondati a 0.01 dB perché il file non cambi per differenze di ultimo bit |
| D30 | Numero di riga del CSV calcolato dall'offset in byte, non da `csv::Position::line` | Il contatore della crate è sbagliato con CRLF e CR (B02) |
| D31 | Un cambio di progetto (*Apri*, *Nuovo*) azzera i risultati e annulla il job in corso (`SimRunner::reset`) | I risultati sono indicizzati per (piano, banda) e gli id dei piani ripartono da zero: senza reset la heatmap del vecchio progetto si agganciava al nuovo (B06) |
| D32 | Pannelli laterali al massimo al 35 % della larghezza della finestra; il pannello dei risultati scorre anche in orizzontale | Le tabelle della calibrazione allargavano il pannello fino a coprire la pianta (B07) |
| D33 | Distribuzione solo tramite archivi su GitHub Releases (`release.yml` su tag `vX.Y.Z`, `scripts/package.sh`), crate con `publish = false` | È un'applicazione, non una libreria; il nome base "wavemap" è affollato (R6). Build con `--locked` e toolchain stable: due build della stessa revisione danno lo stesso binario |
| D34 | Icona disegnata da codice (`examples/gen_icon.rs`, solo crate `png`), incorporata nell'eseguibile e impostata a runtime con `ViewportBuilder::with_icon` | Riproducibile e senza strumenti grafici esterni. Forma come le icone macOS: corpo di 824 px su 1024 con margine trasparente e ombra; angoli a superellisse (raggio 290 px, esponente 4) raccordati a lati dritti. Il runtime copre barra del titolo, barra delle applicazioni e Dock; restano fuori l'icona del file `.exe` (risorsa Windows) e un bundle `.app` per il Finder, che richiedono passi di build in più |
| D35 | Potenza: scala fissa −90…−20 dBm (default) oppure adattata alla pianta, a scelta nel pannello dei risultati; la scelta è uno stato della vista e vale anche per il PNG semplice | Con il massimo a −30 dBm la stanza del router era tutta di un colore (D1 della verifica del 16 nov 2026). La scala adattata usa le celle dentro le stanze, estremi a multipli di 5 dB, ampiezza ≥ 20 dB; la legenda lo dichiara. La fissa resta il default perché permette di confrontare simulazioni |
| D36 | Lingua e tema scelti dal menu Vista e salvati nelle preferenze (schema v2, campo `theme`); la lingua si applica in `main` prima di aprire la finestra | Prima l'inglese era raggiungibile solo con `LANG` e il tema chiaro mai; un errore sulle preferenze va nella barra di stato, non blocca l'avvio |
| D37 | Etichette sopra la heatmap su un riquadro scuro (nero al 73 %) con testo bianco; l'etichetta di una stanza scende sotto un router che la coprirebbe e il nome del router cerca il primo posto libero (destra-sopra, poi sopra / sotto / sinistra / destra a 12-48 pt) | Contrasto ≥ 4,5:1 su ogni colore della scala e su entrambi i temi (test T75); regola semplice e deterministica |

## Sicurezza e robustezza

- Nessuna rete; nessun `unsafe` (`#![forbid(unsafe_code)]`).
- Limiti di dimensione per JSON e CSV (es. 50 MB / 1 M righe) e controllo dei valori (finiti, in intervallo).
- Nessun dato sensibile salvato; nessun segreto nel repository.
- Scrittura atomica dei file per evitare progetti troncati.
- Regressione (it-12): golden su `apartment_2br` e `townhouse_2floor` (±0.5 dB, `tests/regression.rs`); proptest su
  round-trip JSON, geometria e parser CSV.

## Accessibilità

- Heatmap con palette viridis (percettivamente uniforme, leggibile dai daltonici); zone morte anche tratteggiate.
- Testo di avviso: colore che dipende dal tema (ambra su scuro, marrone su chiaro), contrasto ≥ 4.5:1 verificato da test.
- Gli slider di soglia e sensibilità coprono tutto l'intervallo valido (`POWER_LEVEL_RANGE_DBM`, −110…−40 dBm).
- Navigazione da tastiera: quella standard di egui (Tab tra i controlli) più le scorciatoie di annulla/ripristino.

## Prestazioni

- Budget: ≤ 60 s per piano sul riferimento (4 core / 8 GB, 150 m² per piano, 2 piani, 0.25 m, 2 router).
- Accelerazione: griglia uniforme di segmenti per le intersezioni; liste di segmenti illuminati per router; grafo di visibilità degli spigoli precalcolato.
- Memoria: griglia `f32` per banda e piano (es. 2000 m² a 0.25 m ≈ 32.000 celle ≈ 128 KB).
- Parallelismo per righe; avanzamento tramite contatore atomico.

## Estendibilità

L'architettura consente di:
- sostituire il modello di propagazione implementando `PropagationModel`;
- aggiungere una banda (6 GHz) estendendo `Band` e le tabelle;
- aggiungere uno sfondo immagine nella UI senza toccare `core`/`sim`;
- cambiare formato di export senza toccare la simulazione.
