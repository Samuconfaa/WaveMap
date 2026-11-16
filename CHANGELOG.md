# Changelog

Tutte le modifiche rilevanti di WaveMap RF. Formato ispirato a
[Keep a Changelog](https://keepachangelog.com/it-IT/1.1.0/); versioni secondo
[Semantic Versioning](https://semver.org/lang/it/).

## [0.1.1] - 2026-11-16

Correzioni di usabilità dopo la verifica della v0.1.0 e icona dell'applicazione. Il modello di
propagazione non cambia: a parità di progetto i valori calcolati sono gli stessi della v0.1.0.

### Aggiunto
- Menu *Vista* → *Lingua* (italiano / inglese) e *Tema* (sistema / chiaro / scuro), salvati nelle preferenze
  (formato v2: un file v0.1.0 viene aggiornato da solo).
- Scelta dei colori del segnale: *Fissi* o *Adattati* alla pianta.
- Test della diffrazione UTD contro un valore calcolato indipendentemente dal codice.
- Icona dell'applicazione (pianta con heatmap e router), con angoli arrotondati come le icone di
  macOS, mostrata nella barra del titolo, nella barra delle applicazioni e nel Dock. File `.icns`
  per macOS in `src/wavemap-app/assets/icon/`.

### Modificato
- Scala fissa del segnale da −90…−30 a −90…−20 dBm: vicino al router si vedono di nuovo le sfumature. I colori dei
  PNG esportati con la v0.1.0 non sono confrontabili con quelli nuovi.
- "Velocità media (massimo teorico)", con spiegazione al passaggio del mouse.
- Nel catalogo il produttore non viene più ripetuto ("Generic Wi-Fi 6…" invece di "Generic Generic Wi-Fi 6…").
- Sopra la heatmap le etichette hanno un fondo scuro; nome del router ed etichetta della stanza non si sovrappongono.
- Contatore dei controlli scritto come "Errori: 1 · Avvisi: 0" (in inglese era "1 errors").

### Corretto
- Test della degradazione (T39) instabile sulla CI macOS per un margine di tempo troppo stretto.

## [0.1.0] - 2026-11-16

Prima versione pubblica. Il modello è un'approssimazione: prima della calibrazione l'errore
tipico è di **5-10 dB** rispetto alle misure reali.

### Aggiunto
- Editor 2D della pianta su griglia: muri con materiale e spessore, stanze rilevate e nominate,
  porte (aperte/chiuse) e finestre, più piani con quota e solaio, annulla/ripristina.
- Controlli del progetto con messaggi in italiano/inglese (muri scollegati, stanze aperte,
  valori fuori intervallo).
- Database router versionato (JSON) con modelli generici Wi-Fi 4-7 e voci personalizzate;
  più router per progetto, con posizione, altezza e orientamento.
- Simulazione 2D per piano e per banda (2,4 GHz e 5 GHz): percorso diretto con perdita nei muri
  in dB/cm, riflessioni con il metodo delle immagini fino all'ordine 2, diffrazione UTD fino a
  3 spigoli, attenuazione tra piani.
- Simulazione in background con avanzamento, annullamento e degradazione controllata della
  qualità quando il tempo previsto supera il budget, sempre segnalata.
- Risultati: heatmap della potenza (dBm), velocità stimata (Mbps), router che serve ogni zona,
  zone morte sotto soglia, legenda accessibile e palette adatta ai daltonici.
- Export: heatmap PNG (con e senza legenda) e dati JSON.
- Calibrazione da misure reali (CSV): stima dell'esponente di path loss e delle attenuazioni dei
  materiali attraversati (Nelder-Mead con vincoli), report dell'errore prima/dopo su misure di
  addestramento e di controllo, applicazione come singola modifica annullabile.
- Interfaccia in italiano e inglese; parametri RF nascosti fino alla modalità avanzata.
- Archivi di release per Windows (x86_64), macOS (Apple Silicon e Intel) e Linux (x86_64) con
  checksum SHA-256.

### Corretto (durante il test finale)
- Aprire o creare un progetto mostrava ancora la heatmap del progetto precedente.
- Dopo una calibrazione il pannello dei risultati poteva allargarsi fino a coprire la pianta.
- Il messaggio dopo l'applicazione della calibrazione citava Ctrl+Z anche su macOS.

### Limiti noti
- Eseguibili non firmati: macOS (Gatekeeper) e Windows (SmartScreen) mostrano un avviso al primo
  avvio.
- Smoke test manuale eseguito solo su macOS; su Windows e Linux la verifica è affidata a build e
  test automatici della CI.
- Tema chiaro verificato solo con il test di contrasto, non a vista.
- Nessun percorso misto riflessione + diffrazione; nessuna banda a 6 GHz; nessuna immagine di
  sfondo della pianta.

[0.1.1]: https://github.com/Samuconfaa/WaveMap/releases/tag/v0.1.1
[0.1.0]: https://github.com/Samuconfaa/WaveMap/releases/tag/v0.1.0
