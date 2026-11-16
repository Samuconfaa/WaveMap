# Note sulle API esterne e sui formati dati

## API principale

### Nome
**Nessuna API esterna a runtime.** WaveMap RF non effettua chiamate di rete (requisito NFR-08).
Questo documento descrive invece le **interfacce dati locali** (file in ingresso e in uscita).

### URL base
Non applicabile.

### Documentazione ufficiale
Non applicabile. Riferimenti tecnici (solo consultazione, nessun codice riutilizzato): ITU-R P.2040 (effetti dei materiali edili sulla propagazione); Kouyoumjian e Pathak, 1974 (teoria uniforme della diffrazione).

### Autenticazione
Nessuna.

## Interfacce dati locali

| Interfaccia | Direzione | Formato | Scopo |
|---|---|---|---|
| Database router incorporato | Ingresso | JSON (`include_str!`) | Elenco di router forniti con l'app |
| Database router utente | Ingresso/uscita | JSON nella cartella di configurazione | Voci personalizzate |
| Progetto | Ingresso/uscita | JSON `.wmap.json` | Pianta, router, impostazioni, tabelle |
| Misure di calibrazione | Ingresso | CSV | Misure reali per il fit |
| Tabelle (attenuazione, riflessione, solaio, throughput) | Ingresso/uscita | Parte del progetto (JSON) con default incorporati | Parametri configurabili |
| Heatmap | Uscita | PNG | Condivisione |

### 1. Database router (`routers.json`)

Incorporato nel binario da `src/wavemap-core/data/routers.json` (sola lettura); il DB utente ha lo stesso formato e sta in `<cartella di configurazione>/user_routers.json` (`directories`, applicazione `WaveMapRF`; scrittura atomica).

```json
{
  "db_version": 1,
  "routers": [
    {
      "id": "generic-wifi6-4x4",
      "vendor": "Generic",
      "model": "Generic Wi-Fi 6 (802.11ax) 4x4",
      "standard": "ax",
      "antennas": 4,
      "tx_power_dbm": { "ghz_2_4": 20.0, "ghz_5": 23.0 },
      "antenna_gain_dbi": 3.0,
      "channel_width_mhz": { "ghz_2_4": 40, "ghz_5": 160 }
    }
  ]
}
```

Regole di validazione (implementate in `RouterEntry::check`, it-03):
- campi obbligatori: `id` (univoco, non vuoto), `model`, `tx_power_dbm.ghz_2_4`, `tx_power_dbm.ghz_5`, `antenna_gain_dbi`, `standard` ∈ {`n`,`ac`,`ax`,`be`}, `antennas`;
- facoltativi: `vendor` (default `Unknown`), `channel_width_mhz` (default 40 MHz a 2.4 GHz, 160 MHz a 5 GHz; valori ammessi 20/40/80/160/320);
- `tx_power_dbm` > 0 e ≤ 36 dBm; `antenna_gain_dbi` tra 0 e 15; `antennas` tra 1 e 16;
- voci non valide (o con `id` ripetuto) sono **scartate con avviso** (indice e motivo), le altre vengono caricate; il DB utente non può sovrascrivere `id` del DB incorporato;
- errori a livello di file (JSON non valido, `db_version` mancante, `routers` mancante) sono errori; `db_version` più recente di quella supportata è un errore;
- se il DB utente non si legge all'avvio, l'app parte con i soli router incorporati, mostra l'avviso e **non riscrive mai** il file (aggiunte e rimozioni sono rifiutate finché non si risolve);
- il pattern d'antenna delle voci di catalogo è sempre omnidirezionale; il progetto conserva una **copia completa delle specifiche** (`RouterSpec`, con pattern) dei router usati, così si apre anche senza la voce nel DB.

I valori nel DB incorporato sono **approssimazioni tipiche di profili generici**, dichiarate come tali; non sono misure né dati di targa di modelli commerciali.

#### Preferenze (`preferences.json`)

In `<cartella di configurazione>/preferences.json` (macOS: `~/Library/Application Support/WaveMapRF/`):
`{ "schema_version": 2, "lang": "it" | "en" | null, "advanced_mode": false, "theme": "system" | "light" | "dark" }`.

- v1 (fino a v0.1.0) non aveva `theme`: alla lettura diventa v2 con `theme = "system"`, lingua e modalità avanzata
  invariate; viene riscritto come v2 al primo salvataggio (it-15).
- Scritto a ogni cambio dal menu Vista (lingua, tema, modalità avanzata).
- File mancante = default. File danneggiato o più recente = l'app parte con i default e lo dice nella barra di stato
  (mai reset silenzioso, mai dialogo bloccante all'avvio); il primo cambio dal menu lo sovrascrive.
- Lingua all'avvio: preferenza salvata, poi `LC_ALL` / `LC_MESSAGES` / `LANG`, poi italiano.

### 2. CSV di calibrazione

Intestazione obbligatoria: `x,y,floor,dbm,band` (it-11: colonne in qualsiasi ordine, nomi senza distinzione di maiuscole).
Separatore `,`, punto decimale `.`, codifica UTF-8 (BOM ammesso), fine riga LF, CRLF o CR (it-12: il numero di riga
segnalato è calcolato dall'offset in byte, uguale per tutti e tre). Spazi attorno ai valori ignorati,
righe vuote saltate.

| Colonna | Tipo | Regole |
|---|---|---|
| `x`, `y` | numero (m) | Nel riquadro dei muri del piano indicato; non dentro un muro (distanza dall'asse < metà spessore) |
| `floor` | intero (indice da 0) **oppure** nome del piano | Deve esistere (prima l'indice, poi il nome esatto) |
| `dbm` | numero | Tra −110 e 0 |
| `band` | testo | `2.4`, `2.4GHz`, `5`, `5GHz` (anche `2.4 GHz`, maiuscole indifferenti) |

```csv
x,y,floor,dbm,band
2.5,3.0,0,-48.5,2.4
6.0,1.5,0,-61.0,5
4.2,6.8,1,-72.3,2.4
```

Errori per riga (la riga è scartata, le altre restano): coordinate fuori dal piano, piano inesistente, banda non valida, numero non valido,
`dbm` fuori intervallo. Limiti: massimo 100.000 righe e 10 MB. L'esito include numero di riga e motivo.
Rifiutano l'intero file: oltre i limiti (la dimensione si controlla prima di leggere), non UTF-8, intestazione mancante o senza
una delle cinque colonne, nessuna riga di dati, struttura CSV non leggibile. Una riga con un numero di campi diverso
dall'intestazione è scartata. Il CSV non viene salvato nel progetto; i parametri calibrati, se applicati, finiscono in
`settings.path_loss_exponent` e `tables.attenuation` (nessun cambio di schema, it-11).

### 3. Progetto (`.wmap.json`)

Struttura di alto livello (schema **v2** da it-10, DTO in `core::persistence::schema`):

```json
{
  "schema_version": 2,
  "app_version": "0.1.0",
  "name": "Appartamento",
  "next_id": 15,
  "floors": [
    {
      "id": 1, "name": "Piano terra", "elevation_m": 0.0,
      "slab_material": "reinforced_concrete",
      "walls": [
        { "id": 2, "a": [0.0, 0.0], "b": [10.0, 0.0],
          "material": "brick", "thickness_cm": 12.0 }
      ],
      "openings": [
        { "id": 3, "wall": 2, "kind": "door", "offset_m": 2.0, "width_m": 0.9,
          "material": "wood", "thickness_cm": 4.0, "open": false }
      ],
      "rooms": [ { "id": 4, "name": "Soggiorno", "seed": [3.0, 3.0] } ]
    }
  ],
  "routers": [
    { "id": 5, "name": "Router", "floor": 1, "position_m": [2.0, 2.0],
      "height_m": 1.5, "orientation_deg": 0.0,
      "spec": { "id": "generic-wifi6-4x4", "vendor": "Generic", "model": "...",
                "standard": "ax", "antennas": 4,
                "tx_power_dbm": { "ghz_2_4": 20.0, "ghz_5": 23.0 },
                "antenna_gain_dbi": { "ghz_2_4": 3.0, "ghz_5": 3.0 },
                "channel_width_mhz": { "ghz_2_4": 40, "ghz_5": 160 },
                "pattern": { "kind": "omni" } } }
  ],
  "settings": {
    "grid_m": 0.25, "receiver_height_m": 1.0, "receiver_gain_dbi": 0.0,
    "sensitivity_dbm": -90.0, "dead_zone_dbm": -75.0,
    "path_loss_exponent": { "ghz_2_4": 2.0, "ghz_5": 2.0 },
    "reflection_order": 2, "diffraction_order": 2, "time_budget_s": 60.0
  },
  "tables": {
    "attenuation_db_per_cm": { "brick": { "ghz_2_4": 0.7, "ghz_5": 1.0 } },
    "reflection_loss_db": { "brick": 8.0 },
    "slab_loss_db": { "reinforced_concrete": { "ghz_2_4": 18.0, "ghz_5": 24.0 } },
    "throughput": {
      "mac_efficiency": 0.65,
      "rate_20mhz_mbps": { "n": [6.5, "..."], "ac": ["..."], "ax": ["..."], "be": ["..."] },
      "width_factor_n_ac": { "mhz_40": 2.08, "mhz_80": 4.5, "mhz_160": 9.0 },
      "width_factor_ax_be": { "mhz_40": 2.0, "mhz_80": 4.19, "mhz_160": 8.38 },
      "min_rssi_20mhz_dbm": [-82.0, "..."]
    }
  }
}
```

(Le tabelle vere contengono tutti e 5 i materiali: `drywall`, `brick`, `reinforced_concrete`, `glass`, `wood`; un materiale mancante è un errore.)

Differenze rispetto alla bozza iniziale: id numerici (interi, mai riusati, `next_id` persistito); `settings` riflette `SimSettings` reale (sensibilità unica, non per banda); `tables.throughput` è arrivata con lo schema v2 (it-10); `calibration` arriverà con it-12.

Storia dello schema:
- **v1** (it-03): struttura sopra senza `tables.throughput`.
- **v2** (it-10): aggiunta `tables.throughput`. Migrazione `migrate_v1_to_v2`: inserisce la tabella predefinita (i file v1 usavano implicitamente quella), test `v1_step_adds_the_default_throughput_table` e `v1_step_fails_clearly_without_tables`. Le vecchie migrazioni lavorano sul JSON grezzo, quindi il modulo `schema` descrive solo l'ultima versione (il suffisso `V1`/`V2` dei tipi indica la versione in cui sono nati).

Regole:
- `schema_version` intero, incrementato a ogni cambio incompatibile; ogni salto ha una migrazione testata (`migrate_vN_to_vN+1`, su JSON grezzo, in memoria).
- Versione più recente di quella supportata → errore con versione trovata/supportata. Versione più vecchia → migrazione in memoria; il salvataggio scrive l'ultima versione. `schema_version` mancante → errore.
- Migrazione di prova **v0 → v1** (v0 è un layout fittizio pre-release): `title` → `name`, `settings.grid_cm` (cm) → `settings.grid_m` (m), aggiunta di `app_version`. Fixture: `project_v1_old.json` (contiene `schema_version: 0`).
- Dopo il parsing: `Project::check_integrity` (valori finiti e nei limiti, id unici e minori di `next_id`, aperture su muri esistenti, router su piani esistenti, impostazioni e tabelle valide). Il salvataggio fa lo stesso controllo e **rifiuta** progetti non integri (`serde_json` scrive NaN come `null`).
- Campi sconosciuti nello stesso `schema_version` sono ignorati.
- Numeri float: `serde_json` con feature `float_roundtrip` (round-trip esatto, test E15).
- Scrittura atomica: file temporaneo `.<nome>.<pid>.tmp` nella stessa cartella, `sync_all`, rinomina; in caso di errore il temporaneo è rimosso e il file precedente resta intatto.
- I risultati di simulazione **non** sono salvati nel progetto (si ricalcolano); i parametri calibrati sì (tabelle e, da it-12, `calibration`).

### 4. Tabella di throughput (`tables.throughput`, schema v2)

Formula: `Mbps = streams × rate_per_stream(standard, MCS) × fattore_larghezza × efficienza_MAC` (default efficienza 0.65), con l'MCS più alto la cui soglia (alla larghezza `W`: soglia a 20 MHz + `10·log10(W/20)` dB) non supera la potenza ricevuta.

Velocità PHY per stream a 20 MHz, intervallo di guardia 0.8 µs (Mbps), **verificate in it-10** con le tabelle MCS di IEEE 802.11n (HT), 802.11ac (VHT), 802.11ax (HE) e 802.11be (EHT):

| Standard | MCS 0 … massimo |
|---|---|
| n | 6.5, 13, 19.5, 26, 39, 52, 58.5, 65 |
| ac | come n, più MCS 8 = 78 e MCS 9 = 86.7 (a 20 MHz MCS 9 vale solo con 3 o 6 stream; tenuto per la continuità con le larghezze maggiori, dove è sempre valido) |
| ax | 8.6, 17.2, 25.8, 34.4, 51.6, 68.8, 77.4, 86.0, 103.2, 114.7, 129.0, 143.4 |
| be | come ax, più MCS 12 = 154.9 e MCS 13 = 172.1 |

Fattori di larghezza, ricavati come rapporto tra le velocità a 40/80/160 MHz e quelle a 20 MHz delle stesse tabelle:
- n/ac: 135/65 = **2.08**, 292.5/65 = **4.5**, 585/65 = **9.0** (la bozza diceva ≈2.1; corretto);
- ax/be: 286.8/143.4 = **2.0**, 600.5/143.4 = **4.19**, 1201/143.4 = **8.38** (la bozza diceva 4.2 e 8.4; corretto).

Soglie minime di RSSI per MCS a 20 MHz (dBm, sensibilità minima del ricevitore negli standard): MCS 0-7 = −82, −79, −77, −74, −70, −66, −65, −64; MCS 8-9 = −59, −57; MCS 10-11 = −54, −52. MCS 12-13 = −50, −48 sono **approssimazioni** (non verificate con certezza sul testo di 802.11be).
Soglia effettiva di connessione = `max(sensibilità configurata, soglia MCS 0 alla larghezza)`; sotto: 0 Mbps.

Regole di coerenza (in `sim::throughput::Link`): `ac` a 2.4 GHz = `n`; larghezza effettiva = `min(configurata, massimo dello standard sulla banda)` con n 40 MHz, ac/ax/be a 5 GHz 160 MHz, ax/be a 2.4 GHz 40 MHz (320 MHz richiede 6 GHz, fuori scope); `streams = min(antenne, massimo dello standard)` con massimi n 4, ac 8, ax 8, be 16.

Validazione (`ThroughputTable::validate`, EC-12, T34): efficienza in `[0.01, 1]`; soglie finite in `[-120, 0]`, **strettamente crescenti**, da 1 a 14 voci; velocità finite in `[0, 10000]`, **non decrescenti**, al massimo tante quante le soglie; fattori finiti in `[1, 32]` e non decrescenti. Una tabella non valida nel file rende il progetto non caricabile (errore `persist.invalid` con il nome del campo); importata dal pannello avanzato è rifiutata con il motivo.

La tabella si può esportare e importare dal pannello "Parametri avanzati" come file JSON con lo stesso formato di `tables.throughput`.
**La tabella è un'approssimazione documentata e configurabile**: il throughput mostrato è un massimo teorico per un client generico.

### 5. Export dei risultati (it-10)

- **PNG** ("Immagine PNG"): cattura dello schermo (`ViewportCommand::Screenshot`) ritagliata al canvas, che contiene la legenda. Se la cattura non arriva entro 30 frame si salva il PNG semplice e la barra di stato lo dice.
- **PNG semplice**: calcolato sulla CPU, senza testo: ogni cella è un quadrato di `k` pixel (`k = clamp(1024 / lato lungo in celle, 1, 32)`), zone morte tratteggiate in bianco, barra dei colori di 24 px sotto la mappa (con 16 px di margine) per le viste numeriche. RGBA 8 bit.
- **JSON** (`format: "wavemap-result"`, `format_version: 1`):

```json
{
  "format": "wavemap-result", "format_version": 1, "app_version": "0.1.0",
  "project": "Appartamento", "floor": { "id": 1, "name": "Piano terra" }, "band": "ghz_5",
  "grid": { "origin_m": [0.0, 0.0], "cell_m": 0.25, "cols": 40, "rows": 32, "row_order": "bottom_to_top" },
  "quality": { "level": 0, "reflection_order": 2, "diffraction_order": 2, "grid_m": 0.25,
               "restarts": 0, "elapsed_s": 0.02, "over_budget": false },
  "stale": false, "dead_zone_threshold_dbm": -75.0, "sensitivity_dbm": -90.0,
  "routers": [ { "index": 0, "id": 5, "name": "Router" } ],
  "power_dbm": [-41.27, null, "..."],
  "throughput_mbps": [1874.86, 0.0, "..."],
  "best_router": [0, null, "..."],
  "accuracy_note": "Approximate model: typical error 5-10 dB before calibration. ..."
}
```

Gli array sono per righe dal basso (`y` minima) verso l'alto, `cols × rows` voci; `null` = nessun router raggiunge la cella. Valori arrotondati a 0.01. I risultati restano fuori dal file di progetto (si ricalcolano).

### Endpoint utilizzati

Non applicabile (nessuna API di rete).

### Formato risposta

Non applicabile. I formati sono descritti nella sezione "Interfacce dati locali".

### Limiti noti

| Limite | Valore | Conseguenza |
|---|---|---|
| Dimensione file di progetto | 50 MB | Rifiuto con messaggio |
| Righe CSV | 100.000 / 10 MB | Rifiuto con messaggio |
| Griglia minima | 0.05 m | Valori inferiori rifiutati |
| Banda 6 GHz | Non supportata | Fuori scope v1 |
| Risultati di simulazione | Non persistiti | Si ricalcolano; solo le impostazioni sono salvate |
| Larghezza massima canale | 160 MHz (320 MHz di `be` non modellati) | Documentato |
| Tabella throughput | 1-14 MCS per standard | Rifiuto con messaggio |

### Problemi riscontrati

- it-03: il parser float di default di `serde_json` può sbagliare di 1 ULP (E15 ha trovato `-224.52112851929363` → `...365`): attivata la feature `float_roundtrip`.
- it-03: `serde_json` serializza NaN/∞ come `null` senza errore: il salvataggio controlla l'integrità prima di scrivere.
- Da annotare qui eventuali altre incompatibilità di formato o migrazioni difficili.

### Golden di regressione (it-12)

`src/wavemap-sim/tests/fixtures/{apartment_2br,townhouse_2floor}.golden.json`: file di test, non letti dall'app.

```json
{ "plan": "apartment_2br", "tolerance_db": 0.5,
  "probes": [ { "floor": 0, "band": "2.4", "x": 3.0, "y": 2.0, "dbm": -23.53 } ] }
```

`floor` è l'indice del piano, `band` è `"2.4"` o `"5"`, `dbm` è la potenza del miglior router nella cella che contiene
`(x, y)` con le impostazioni di default, arrotondata a 0.01 dB. Si rigenerano solo con `WAVEMAP_BLESS=1` dopo aver
rivisto le differenze (skill `wavemap-golden`).

### Dati di prova per sviluppo offline

I file di prova si trovano in `src/wavemap-sim/tests/fixtures/` e `src/wavemap-core/tests/`:
- `apartment_2br.wmap.json`: appartamento di riferimento a un piano (10 m × 8 m, muri esterni in mattone 30 cm, interni in cartongesso 10 cm, 3 stanze, 1 router, una porta);
- `townhouse_2floor.wmap.json`: due piani con solaio in cemento armato e router al piano terra;
- `measurements_valid.csv`, `measurements_invalid.csv`;
- `routers_valid.json`, `routers_invalid.json` (it-03, in `src/wavemap-core/tests/fixtures/`);
- `project_v1_old.json` (migrazione da schema 0) e `project_future.json` (schema 99), stesso percorso (it-03);
- golden: `apartment_2br.golden.json`, `townhouse_2floor.golden.json` (valori sulle sonde, tolleranza ±0.5 dB).
Struttura identica ai file reali.
