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

```json
{
  "db_version": 1,
  "routers": [
    {
      "id": "example-ax-4x4",
      "model": "Esempio AX 4x4",
      "vendor": "Esempio",
      "tx_power_dbm": { "ghz_2_4": 20.0, "ghz_5": 23.0 },
      "antenna_gain_dbi": 3.0,
      "standard": "ax",
      "antennas": 4
    }
  ]
}
```

Regole di validazione:
- campi obbligatori: `id` (univoco), `model`, `tx_power_dbm.ghz_2_4`, `tx_power_dbm.ghz_5`, `antenna_gain_dbi`, `standard` ∈ {`n`,`ac`,`ax`,`be`}, `antennas` ≥ 1;
- `tx_power_dbm` > 0 e ≤ 36 dBm; `antenna_gain_dbi` tra 0 e 15;
- voci non valide sono **scartate con avviso** (le altre vengono caricate); il DB utente non può sovrascrivere `id` del DB incorporato;
- il progetto conserva una **copia delle specifiche** dei router usati, così si apre anche senza la voce nel DB.

I valori nel DB incorporato sono approssimazioni di dati di targa; non sono misure.

### 2. CSV di calibrazione

Intestazione obbligatoria: `x,y,floor,dbm,band`. Separatore `,`, punto decimale `.`, codifica UTF-8, fine riga LF o CRLF.

| Colonna | Tipo | Regole |
|---|---|---|
| `x`, `y` | numero (m) | Nel riquadro del piano indicato; non dentro un muro |
| `floor` | intero (indice da 0) **oppure** nome del piano | Deve esistere |
| `dbm` | numero | Tra −110 e 0 |
| `band` | testo | `2.4`, `2.4GHz`, `5`, `5GHz` |

```csv
x,y,floor,dbm,band
2.5,3.0,0,-48.5,2.4
6.0,1.5,0,-61.0,5
4.2,6.8,1,-72.3,2.4
```

Errori per riga (la riga è scartata, le altre restano): coordinate fuori dal piano, piano inesistente, banda non valida, numero non valido,
`dbm` fuori intervallo. Limiti: massimo 100.000 righe e 10 MB. L'esito include numero di riga e motivo.

### 3. Progetto (`.wmap.json`)

Struttura di alto livello (schema v1):

```json
{
  "schema_version": 1,
  "app_version": "0.1.0",
  "name": "Appartamento",
  "floors": [
    {
      "id": "f0", "name": "Piano terra", "elevation_m": 0.0,
      "slab_material": "reinforced_concrete",
      "walls": [
        { "id": "w1", "a": [0.0, 0.0], "b": [10.0, 0.0],
          "material": "brick", "thickness_cm": 30.0 }
      ],
      "openings": [
        { "id": "o1", "wall": "w1", "kind": "door", "offset_m": 2.0, "width_m": 0.9,
          "material": "wood", "thickness_cm": 4.0, "open": false }
      ],
      "rooms": [ { "id": "r1", "name": "Soggiorno", "seed": [3.0, 3.0] } ]
    }
  ],
  "routers": [
    { "id": "rt1", "spec": { "...": "copia di RouterSpec" },
      "floor": "f0", "position_m": [2.0, 2.0], "height_m": 1.5,
      "orientation_deg": 0.0, "pattern": { "kind": "omni" } }
  ],
  "settings": {
    "grid_m": 0.25, "dead_zone_dbm": -75.0,
    "sensitivity_dbm": { "ghz_2_4": -85.0, "ghz_5": -80.0 },
    "reflection_order": 2, "diffraction_order": 2, "time_budget_s": 60,
    "path_loss_exponent": { "ghz_2_4": 2.0, "ghz_5": 2.0 },
    "receiver_height_m": 1.0, "receiver_gain_dbi": 0.0
  },
  "tables": { "attenuation_db_per_cm": {}, "reflection_loss_db": {}, "slab_loss_db": {}, "throughput": {} },
  "calibration": null
}
```

Regole:
- `schema_version` intero, incrementato a ogni cambio incompatibile; ogni salto ha una migrazione testata (`migrate_vN_to_vN+1`).
- Versione più recente di quella supportata → errore con versione richiesta/supportata. Versione più vecchia → migrazione in memoria; il salvataggio scrive l'ultima versione.
- Tutti i numeri devono essere finiti; unità nei nomi dei campi (`_m`, `_cm`, `_dbm`, `_db`, `_deg`).
- Scrittura atomica (file temporaneo + rinomina).
- I risultati di simulazione **non** sono salvati nel progetto (si ricalcolano); i parametri calibrati sì (`calibration` e tabelle).

### 4. Tabella di throughput (parte di `tables.throughput`)

Formula: `Mbps = streams × rate_per_stream(standard, larghezza, MCS) × efficienza_MAC` (default efficienza 0.65).

Velocità PHY per stream a 20 MHz, intervallo di guardia 0.8 µs (Mbps), **approssimazioni da verificare contro lo standard in it-10**:

| Standard | MCS 0 … massimo |
|---|---|
| n | 6.5, 13, 19.5, 26, 39, 52, 58.5, 65 |
| ac | come n, più MCS 8 = 78 |
| ax | 8.6, 17.2, 25.8, 34.4, 51.6, 68.8, 77.4, 86.0, 103.2, 114.7, 129.0, 143.4 |
| be | come ax, più MCS 12 = 154.9, MCS 13 = 172.1 |

Moltiplicatori di larghezza (approssimati): 40 MHz ≈ ×2.1, 80 MHz ≈ ×4.5, 160 MHz ≈ ×9 (n/ac); ≈ ×2.0, ×4.2, ×8.4 (ax/be).

Soglie minime di RSSI per MCS a 20 MHz (approssimate, dBm): MCS 0-7 = −82, −79, −77, −74, −70, −66, −65, −64; MCS 8-9 = −59, −57; MCS 10-11 = −54, −52; MCS 12-13 = −50, −48.
Per larghezza `W`: soglia + `10·log10(W/20)` dB. Soglia effettiva di connessione = `max(sensibilità configurata, soglia MCS 0 alla larghezza)`.

Regole di coerenza: larghezza effettiva = `min(configurata, massimo dello standard/banda)`; `ac` a 2.4 GHz = `n`; `streams = min(antenne, massimo dello standard)` con massimi n 4, ac 8, ax 8, be 16.

Validazione: soglie MCS strettamente crescenti; velocità non decrescenti; nessun valore negativo o non finito.
**La tabella è un'approssimazione documentata e configurabile**: il throughput mostrato è un massimo teorico per un client generico.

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

### Problemi riscontrati

- Sviluppo non iniziato. Annotare qui eventuali incompatibilità di formato o migrazioni difficili incontrate.

### Dati di prova per sviluppo offline

I file di prova si trovano in `src/wavemap-sim/tests/fixtures/` e `src/wavemap-core/tests/`:
- `apartment_2br.wmap.json`: appartamento di riferimento a un piano (10 m × 8 m, muri esterni in mattone 30 cm, interni in cartongesso 10 cm, 3 stanze, 1 router, una porta);
- `townhouse_2floor.wmap.json`: due piani con solaio in cemento armato e router al piano terra;
- `measurements_valid.csv`, `measurements_invalid.csv`;
- `routers_valid.json`, `routers_invalid.json`;
- `project_v1_old.json` (migrazione) e `project_future.json` (versione più recente);
- golden: `apartment_2br.golden.json`, `townhouse_2floor.golden.json` (valori sulle sonde, tolleranza ±0.5 dB).
Struttura identica ai file reali.
