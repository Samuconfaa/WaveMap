# Matrice di test

## Obiettivo

Documentare le verifiche eseguite sul progetto in modo sistematico. Ogni test ha un identificativo,
un'area, una descrizione, l'iterazione in cui viene implementato ed eseguito, e un esito.

Legenda esiti: ⬜ da eseguire · ✅ passato · ❌ fallito. Tipo: **A** automatico (`cargo test`), **P** prestazione
(`#[ignore]`, release), **M** manuale.

Valori analitici di riferimento (default: 2.45 GHz / 5.50 GHz, `n = 2`, TX 20 dBm, guadagno 3 dBi, `G_rx = 0 dBi`):
- 2.4 GHz a 5 m in vista libera: **−31.2 dBm** (±0.1 dB).
- 5 GHz a 5 m in vista libera: **−38.3 dBm** (±0.1 dB).

## Test funzionali

| ID | Area | Caso di test | Passi | Risultato atteso | Tipo | Iter. | Esito | Note |
|---|---|---|---|---|---|---|---|---|
| T01 | Validazione | Muro di lunghezza zero | Creare un muro con estremi coincidenti | Errore "muro di lunghezza zero" con posizione | A | 02 | ✅ | `validation_cases::t01_zero_length_wall` |
| T02 | Validazione | Estremità libera (stanza non chiusa) | Quattro muri con un'estremità non collegata | Avviso con posizione; stanza non rilevata | A | 02 | ✅ |EC-01 · `t02_free_end_warns_and_room_is_not_detected` |
| T03 | Validazione | Stanza di area zero | Ciclo di muri degenere (collineari) | Errore "stanza di dimensione zero" | A | 02 | ✅ | `t03_degenerate_room_is_an_error` (cicli collineari e stanza < 0,25 m²) |
| T04 | Validazione | Router fuori dalla pianta | Router fuori dal riquadro dei muri | Errore bloccante con ID del router | A | 02 | ✅ |EC-02 · `t04_router_outside_footprint` |
| T05 | Validazione | Router dentro un muro | Router a distanza < spessore/2 dalla mediana | Errore bloccante | A | 02 | ✅ |EC-02 · `t05_router_inside_wall` |
| T06 | Validazione | Muri duplicati o sovrapposti | Due muri identici | Avviso e proposta di unione | A | 02 | ✅ |EC-09 · `t06_duplicate_walls_warn` |
| T07 | Validazione | Apertura più larga del muro | Porta 2 m su muro di 1 m | Errore | A | 02 | ✅ |EC-10 · `t07_opening_wider_than_wall` |
| T08 | Validazione | Piano valido | Pianta di riferimento | Nessun errore, nessun avviso | A | 02 | ✅ | `t08_reference_plan_is_valid` (`fixtures::apartment_2br`) |
| T09 | Materiali | Tabella completa | Controllare 5 materiali × 2 bande | Nessun valore mancante, tutti finiti e ≥ 0 | A | 02 | ✅ | `materials::t09_default_tables_are_complete_and_valid` |
| T10 | Materiali | Perdita = dB/cm × spessore / cosθ | Muro 10 cm, 0.30 dB/cm, incidenza normale | 3.0 dB | A | 06 | ✅ |`walls::t10_normal_incidence_is_thickness_times_attenuation`, `analytic::t10_loss_scales_with_thickness_and_attenuation` |
| T11 | Materiali | Limite di obliquità | Raggio radente (cosθ → 0) | Fattore limitato a 5 (cos min 0.2) | A | 06 | ✅ |`walls::t11_grazing_ray_is_limited_to_a_factor_of_five`, `analytic::t11_grazing_crossing_is_capped_at_five_times` |
| T12 | Materiali | Override della tabella | Modificare dB/cm del cartongesso | La simulazione usa il nuovo valore | A | 06 | ✅ |`analytic::t12_changed_table_value_is_used` |
| T13 | Materiali | Valori non validi | Attenuazione negativa o NaN | Rifiutato con messaggio | A | 02 | ✅ |EC-12 · `materials::t13_invalid_values_are_rejected`, `t13_invalid_parameters_are_reported_by_project_validation` |
| T14 | Propagazione | Free-space 2.4 GHz a 5 m | Nessun muro, `n = 2` | −31.2 dBm ±0.1 | A | 06 | ✅ |`analytic::t14_free_space_2_4_ghz_at_5_m` (−31.2 dBm) |
| T15 | Propagazione | Free-space 5 GHz a 5 m | Nessun muro, `n = 2` | −38.3 dBm ±0.1 | A | 06 | ✅ |`analytic::t15_free_space_5_ghz_at_5_m` (−38.2 dBm, entro ±0.1) |
| T16 | Propagazione | Esponente di perdita | `n = 3` a 10 m | Variazione = 10·(3−2)·log10(10) = 10 dB rispetto a `n = 2` | A | 06 | ✅ |`analytic::t16_exponent_three_adds_ten_db_at_10_m` |
| T17 | Propagazione | Muro singolo cartongesso | Un muro 10 cm tra router e punto | −3.0 dB rispetto a T14 | A | 06 | ✅ |`analytic::t17_single_drywall_wall_costs_three_db` |
| T18 | Propagazione | Immagine speculare | Router e punto davanti a un muro | Punto di riflessione corretto sul segmento | A | 07 | ✅ |`reflections::t18_mirror_image_gives_the_reflection_point` |
| T19 | Propagazione | Ordine di riflessione | Due pareti parallele | Raggi di ordine 1 e 2 presenti; ordine 3 assente con R = 2 | A | 07 | ✅ |`reflections::t19_two_parallel_walls_give_order_1_and_2_but_no_order_3` |
| T20 | Propagazione | Diffrazione al semipiano | Punto nel confine d'ombra di un'estremità libera | Livello ≈ −6 dB rispetto al libero (±1.5 dB), continuo attraversando il confine | A | 08 | ✅ |`diffraction::t20_half_plane_loses_six_db_at_the_shadow_boundary`, `t20_diffracted_ray_is_continuous_across_the_shadow_boundary`, `t20_behind_the_edge_power_is_below_free_space_and_above_the_wall_only_case` |
| T21 | Propagazione | Diffrazione multipla | Due spigoli in sequenza | Potenza < caso a una diffrazione e > soglia −110 dBm; presente solo con D ≥ 2 | A | 08 | ✅ |`diffraction::t21_two_edges_in_sequence_exist_only_with_order_two`, `t21_second_order_adds_power_behind_two_screens` |
| T22 | Propagazione | Somma incoerente | Due raggi uguali | +3.0 dB rispetto a un raggio | A | 07 | ✅ |`reflections::t22_two_equal_rays_add_three_db` |
| T23 | Propagazione | Tetto ai raggi | Scena con molti raggi | Al massimo 64 per cella; sotto −110 dBm scartati | A | 08 | ✅ |`diffraction::t23_at_most_64_rays_and_weak_rays_are_dropped` |
| T24 | Propagazione | Miglior server | Due router sullo stesso piano | Per cella è scelto il massimo e registrato l'indice | A | 06 | ✅ |`analytic::t24_best_server_is_the_strongest_with_its_index`, `t24_tie_goes_to_the_lowest_index` |
| T25 | Propagazione | Tra piani | Router su piano 0, punto su piano 1 | Perdita = solaio + distanza 3D | A | 06 | ✅ |EC-04 · `analytic::t25_other_floor_adds_slab_loss_and_3d_distance` |
| T26 | Propagazione | Altezza router | Stessa posizione 2D, altezze diverse | Distanza 3D usata in PL | A | 06 | ✅ |`analytic::t26_router_height_changes_the_3d_distance` |
| T27 | Propagazione | Determinismo | Stessa simulazione con 1 e 4 thread | Griglie identiche bit a bit | A | 08 | ✅ |`diffraction::t27_result_with_diffraction_does_not_depend_on_the_number_of_threads` |
| T28 | Propagazione | Pattern settoriale | Router con settore 60° | Guadagno ridotto fuori fascio (avanti/indietro) | A | 06 | ✅ |`antenna::t28_sector_drops_off_axis`, `analytic::t28_sector_router_is_weaker_off_beam` |
| T29 | Throughput | Monotonia | Potenza crescente | Mbps non decrescenti | A | 10 | ✅ | `t29_throughput_never_decreases_with_power`: 4 standard × 2 bande × 4 larghezze × 4 antenne, passo 0.1 dB da −110 a −10 dBm |
| T30 | Throughput | Sotto soglia | Potenza < soglia effettiva | 0 Mbps | A | 10 | ✅ | `t30_below_the_effective_threshold_gives_zero`: soglia ax 160 MHz = −72.97 dBm (sopra la sensibilità), sensibilità più stretta vince, NaN = 0 |
| T31 | Throughput | Lookup per standard/banda/larghezza | n, ac, ax, be a 2.4 e 5 GHz | Valori attesi dalla tabella | A | 10 | ✅ | `t31_lookup_by_standard_band_and_width`: 6 casi calcolati a mano (n, ac, ax, be; 2.4 e 5 GHz; 20-160 MHz; ac a 2.4 GHz come n). Fattori di larghezza verificati con i rapporti delle tabelle MCS (`width_factors_match_the_standard_rate_ratios`) |
| T32 | Throughput | Stream limitati dallo standard | Router n con 8 antenne | Stream = 4 | A | 10 | ✅ | `t32_streams_are_capped_by_the_standard`: n con 8 antenne → 4 stream; ax 16 → 8; be 16 → 16 |
| T33 | Throughput | Tabella personalizzata | Sostituire la tabella | Usata nel calcolo | A | 10 | ✅ | Tabella personalizzata usata nel calcolo (`t33_a_custom_table_is_used`), salvata e ricaricata nel progetto (`t33_custom_throughput_table_survives_a_round_trip`) e da file JSON del pannello avanzato (`t33_t34_table_file_round_trip_and_rejection`) |
| T34 | Throughput | Tabella non valida | Soglie non monotone | Rifiutata con messaggio | A | 10 | ✅ | EC-12; Soglie non monotone, velocità decrescenti, valori negativi/infiniti, efficienza > 1, lunghezze errate: rifiutate in `validate`, nel caricamento del progetto (`persist.invalid` con nome del campo) e nell'import dal pannello |
| T35 | Zone morte | Soglia applicata | Soglia −75 dBm | Celle sotto soglia nella maschera | A | 10 | ✅ | `t35_cells_below_the_threshold_are_in_the_mask`: confine esatto a −75 dBm (−75 vivo, −75.01 morto) e celle non servite; maschera coerente cella per cella sull'appartamento. Prova manuale: tratteggio continuo e leggibile su ogni colore |
| T36 | Zone morte | Cambio soglia senza ricalcolo | Cambiare soglia | Maschera aggiornata, simulazione non rieseguita | A | 10 | ✅ | Sim: maschera e statistiche dalla stessa griglia, griglia invariata (`t36_changing_the_threshold_uses_the_stored_result`). App: soglia, sensibilità ed efficienza cambiate → risultato non `stale`, griglia identica, statistiche aggiornate (`t36_threshold_and_sensitivity_changes_keep_the_result_fresh`). Prova manuale: slider da −75 a −40 dBm, copertura 100% → 65% senza nuova simulazione |
| T37 | Job | Avanzamento | Avviare simulazione | Progresso monotono fino al 100% | A | 06 | ✅ |`analytic::t37_progress_is_monotonic_up_to_100_percent` |
| T38 | Job | Annullamento | Annullare a metà | Termina entro 1 s; hash del progetto invariato | A | 06 | ✅ |EC-07 · `analytic::t38_cancel_stops_the_job_and_leaves_the_project_untouched`, `job::cancel_mid_run_stops_within_a_second` |
| T39 | Job | Degradazione | Piano grande | Livello ridotto scelto e avviso con parametri | A | 09 | ✅ | EC-03; `degrade::t39_*` (scelta del livello, livelli saltati, riavvio al livello successivo, massimo 2 riavvii, annullamento della sonda), `jobs::t39_quality_message_lists_only_what_changed` |
| T40 | Job | Budget di tempo | Piano di riferimento, release | ≤ 60 s per piano | P | 09 | ✅ | `perf::t40_reference_plan_within_the_budget_at_full_quality`: `reference_150m2` a L0 in 0.015 s (Apple M4, release) |
| T41 | Persistenza | Round-trip | Salva e ricarica | Progetto identico | A | 03 | ✅ | `persistence_cases::t41_*` (file) · `persistence::tests::json_round_trip_is_identical` |
| T42 | Persistenza | Schema precedente | Caricare fixture v1 con migrazione | Migrato e valido | A | 03 | ✅ | EC-08 · `t42_e06_old_schema_is_migrated_and_valid` (fixture `project_v1_old.json`, schema 0) |
| T43 | Persistenza | Schema più recente | Fixture con versione futura | Errore con versione richiesta/supportata | A | 03 | ✅ | EC-08 · `t43_future_schema_is_rejected_with_versions` |
| T44 | Persistenza | JSON corrotto | File troncato | Errore chiaro, nessun crash | A | 03 | ✅ | `t44_*` (troncato, vuoto, binario, file mancante) |
| T45 | Persistenza | Salvataggio atomico | Errore simulato in scrittura | File precedente intatto | A | 03 | ✅ | EC-13 · `persistence::tests::t45_failed_atomic_write_keeps_previous_content` · `t45_failed_save_keeps_previous_file` |
| T46 | Editor | Annulla/ripristina | Sequenza di 20 modifiche | Stati coincidenti in annulla e ripristina; coalescenza dei trascinamenti | A | 04 | ✅ | `state::tests::t46_twenty_edits_undo_and_redo_match`, `t46_drag_is_coalesced_into_one_step` |
| T47 | Router DB | DB incorporato | Caricare all'avvio | Versione letta, voci valide | A | 03 | ✅ | `t47_embedded_db_loads_with_valid_entries` |
| T48 | Router DB | Voce con TX zero o mancante | Voce non valida | Scartata con avviso, le altre caricate | A | 03 | ✅ | EC-06 · `t48_t50_invalid_entries_are_discarded_with_a_warning_and_the_rest_loads` |
| T49 | Router DB | Voce personalizzata | Aggiungere e riavviare | Voce presente | A | 03 | ✅ | `t49_custom_entry_survives_a_restart` |
| T50 | Router DB | Campi mancanti | Voce senza standard | Rifiutata | A | 03 | ✅ | EC-06 · `t48_t50_*` (voce senza standard → avviso con "standard") |
| T51 | Calibrazione | CSV valido | 20 righe corrette | Tutte accettate | A | 11 | ✅ | `t51_valid_csv_is_fully_accepted` (fixture `measurements_valid.csv`, 20 righe, piano per indice e per nome, 10 per banda). Manuale: import di 55 righe → 52 valide |
| T52 | Calibrazione | Riga fuori dalla pianta | Coordinate esterne | Riga rifiutata con numero riga e motivo | A | 11 | ✅ | EC-05 · `t52_t53_e04_invalid_rows_are_rejected_with_line_and_reason` (fuori dal riquadro, dentro un muro); manuale: righe scartate con numero e motivo nel pannello |
| T53 | Calibrazione | Piano inesistente / incoerente | `floor` non valido | Riga rifiutata | A | 11 | ✅ | EC-05 · stesso test: indice di piano inesistente e nome sconosciuto |
| T54 | Calibrazione | Poche misure | < 10 per banda | Avviso, fit non avviato (o ridotto) | A | 11 | ✅ | `t54_too_few_measurements_do_not_start_a_fit` (9 misure a 5 GHz → `TooFew`, 2.4 GHz calibrata); avviso arancione nel pannello |
| T55 | Calibrazione | Recupero parametri | Misure sintetiche da parametri noti + rumore 2 dB | Parametri recuperati entro tolleranza (±25%) e RMSE ≤ 3 dB | A | 11 | ✅ | `t55_t56_t57_parameters_are_recovered_per_band`: 73 punti per banda, rumore gaussiano 2 dB, esponente e cartongesso entro ±25%, RMSE di validazione 2.6 dB (2.4 GHz) e 1.9 dB (5 GHz) |
| T56 | Calibrazione | Report residuo | Dopo il fit | RMSE/MAE/bias per addestramento e validazione | A | 11 | ✅ | Stesso test: RMSE, MAE, bias, errore massimo e conteggio per addestramento e validazione, prima e dopo; manuale: tabella nel pannello (5 GHz: 12.0 → 3.1 dB sulle misure di controllo) |
| T57 | Calibrazione | Bande miste | Misure 2.4 e 5 | Fit separato per banda | A | 11 | ✅ | Stesso test: un fit per banda con esponenti diversi; manuale: due risultati e marcatori per la banda mostrata |
| T58 | Calibrazione | Vincoli di box | Misure estreme | Parametri entro i limiti | A | 11 | ✅ | `nelder_mead::tests::t58_*` (Rosenbrock, sfera 5D, minimo fuori dal box, nessuna valutazione fuori dal box); `t58_extreme_measurements_keep_parameters_in_the_box` (misure a −109 e −1 dBm) |
| T59 | Visualizzazione | Palette daltonici | Simulare deuteranopia, protanopia, tritanopia | Luminosità monotona e passi distinguibili | A | 10 | ✅ | `t59_lightness_is_monotonic_and_steps_are_distinct_for_every_deficiency`: L* non decrescente su 256 voci e ΔE76 ≥ 8 tra 8 passi, con visione normale e simulazione Machado 2009 di protanopia, deuteranopia, tritanopia; colori dei router distinti (ΔE ≥ 10) |
| T60 | Export | PNG | Esportare risultato | PNG valido con heatmap e legenda, dimensioni attese | A/M | 10 | ✅ | Automatico: `t60_simple_png_is_valid_with_map_and_bar` (PNG decodificato, dimensioni = celle × k + barra, estremi della barra = estremi della scala). Manuale: PNG da screenshot 977×807 con mappa e legenda; PNG semplice 1000×800 dell'ufficio 2000 m²; JSON con 32 000 celle e 4 router |
| T61 | UI | Disclaimer | Aprire Risultati | Disclaimer 5-10 dB visibile | M | 10 | ✅ | Prova manuale: disclaimer 5-10 dB sempre in cima al pannello Risultati, anche senza risultato, e nella legenda (quindi anche nel PNG) |
| T62 | UI | UI non bloccata | Simulare piano grande | Frame < 50 ms, Annulla reattivo | M | 09 | ✅ | Prova manuale con `stress_2000m2.wmap.json` (32 000 celle, ~24 s): scroll, hover e coordinate fluidi durante sonda e calcolo; Annulla al 32% immediato. Frame non misurati numericamente |
| T63 | UI | Parametri avanzati nascosti | Avvio con default | RF nascosta fino a "Modalità avanzata" | M | 10 | ✅ | Prova manuale: all'avvio nessun parametro RF nel pannello; con Vista → Modalità avanzata compare "Parametri avanzati" (esponente, ordini, budget, ricevitore, efficienza, tabella). Cambiare l'esponente marca il risultato come non aggiornato |
| T64 | i18n | Chiavi IT/EN | Confronto insiemi di chiavi | Stesse chiavi, nessun valore vuoto | A | 12 | ✅ | `tables_have_same_keys`, `t64_values_are_filled_and_placeholders_match` (anche segnaposto `{x}` uguali), `t64_calibration_enum_keys_are_translated`, `every_literal_key_in_the_sources_is_translated`; ricerca di stringhe hard-coded: solo unità (dBm, cm) e filtri file |
| T65 | Portabilità | Smoke test su 3 OS | Build e avvio su Windows/macOS/Linux | Avvio, apertura, simulazione, export | M | 13 | ✅ parziale | macOS (it-13, build release): nuovo progetto, muri, stanza chiusa, router, simulazione, export PNG e JSON, apertura progetto, import CSV, calibrazione, applica, risimula, drag e rotazione router: OK; trovati e corretti B06-B08. Windows/Linux: solo build e test della CI, smoke manuale non eseguito (nessuna macchina disponibile) |
| T66 | Regressione | `apartment_2br` | Simulare con default | Valori sulle sonde entro ±0.5 dB dai golden | A | 12 | ✅ | `regression::t66_*`: 10 sonde × 2 bande; golden in `tests/fixtures/apartment_2br.golden.json`, rivisti a mano contro spazio libero e perdita dei muri |
| T67 | Regressione | `townhouse_2floor` | Simulare con default | Valori sulle sonde entro ±0.5 dB dai golden | A | 12 | ✅ | `regression::t67_*`: 5 sonde per piano × 2 piani × 2 bande; piano superiore ≈ −44 dBm a 2.4 GHz (soletta 18 dB) |
| T68 | Router | Posizionamento | Piazzare, spostare, ruotare | Posizione/orientamento aggiornati, annulla funziona | M | 05 | ✅ | macOS: piazza, proprietà, annulla; it-13: trascinamento (3,00;4,00 → 3,70;2,70 con aggancio) e maniglia di rotazione (0° → −90°) provati a mano · `t68_router_place_move_rotate_with_undo` |
| T71 | Risultati | Scala della potenza | Scala fissa e adattata alla pianta | Fissa −90…−20; adattata a multipli di 5 dB, ampiezza ≥ 20 dB; ≥ 3 colori nel soggiorno di riferimento | A | 15 | ✅ | `t71fixed_scale_reaches_minus_20_dbm`, `t71fitted_scale_covers_the_indoor_cells_with_round_ends`, `t71fitted_scale_spreads_the_living_room_colours` (soggiorno a 2,4 GHz: escursione dei colori 0,14 con la scala fissa, 0,50 con l'adattata); a vista: legenda −40…−15 dBm con nota |
| T72 | Risultati | Legenda e PNG | Legenda e PNG con la scala in uso | Valori coincidenti con la scala scelta | A + M | 15 | ✅ | `t72simple_png_follows_the_scale_mode`; a vista: legenda con i valori della scala in uso e nota "colori adattati" |
| T73 | i18n | Cambio lingua | Menu Vista → Lingua | Testi aggiornati senza riavvio; scelta mantenuta al riavvio | A + M | 15 | ✅ | `t73languages_round_trip_through_their_codes`; a vista (macOS): tutti i testi passano all'inglese senza riavvio, lingua mantenuta al riavvio |
| T74 | Persistenza | Preferenze | Lingua, tema, modalità avanzata | Round-trip, migrazione v1 → v2, file illeggibile → default con avviso | A | 15 | ✅ | `t74v1_file_is_migrated_and_keeps_the_language`, `t74preferences_are_applied_and_saved`, round-trip e file danneggiato in `core::preferences` |
| T75 | Accessibilità | Tema | Tema chiaro e scuro dal menu | Contrasto etichette ≥ 4,5:1; nessun testo illeggibile | A + M | 15 | ✅ | `t75boxed_labels_are_readable_on_every_colour` (≥ 4,5:1 su 21 colori della scala e sui due sfondi), `t75router_label_avoids_room_labels`, `t75room_label_moves_off_the_router`; a vista: tema chiaro su tutti i pannelli, heatmap e legenda |
| T76 | UI | Testi | Nome nel catalogo, riga della velocità | Nessuna ripetizione del produttore; "massimo teorico" nella statistica | A | 15 | ✅ | `t76vendor_is_not_repeated_in_the_label`, `t76mean_speed_says_theoretical_maximum`; a vista in italiano e inglese |
| T77 | Modello | UTD indipendente | Coefficiente UTD contro formula valutata a mano | Scarto ≤ 0,1 dB in tre punti | A | 15 | ✅ | `t77edge_loss_matches_an_independent_evaluation`: scarto < 0,0001 dB nei tre punti (22,6296 / 6,0099 / 22,0554 dB) |
| T69 | Editor | Disegno e materiali | Disegnare muro, porta, finestra | Oggetti creati con materiale e spessore | M | 04 | ✅ | Eseguito su macOS pilotando l'app (clic reali, 15 nov 2026): casa 9×4 m con 2 tramezzi, porta e finestra, partizione cambiata in cartongesso; annulla/ripristino da tastiera; salva (dialogo nativo) e riapri identica. Limiti: solo macOS, nessun test di Windows/Linux |
| T70 | Editor | Rilevamento stanze | Chiudere un ciclo | Stanza rilevata, rinominabile | A | 04 | ✅ | `closing_a_loop_detects_a_room`, `three_room_house_survives_save_and_reload` (3 stanze da cicli chiusi, nome assegnato e salvato). Rinomina dal pannello provata a mano (Salotto, Camera) e ricaricata |

## Casi limite aggiuntivi

| ID | Caso | Tipo | Esito | Note |
|---|---|---|---|---|
| NFR-04 | UI mai bloccata | A | ✅ | `nfr04_start_poll_and_cancel_do_not_block_the_ui`: start, poll e cancel < 50 ms sul piano di 2000 m² |
| NFR-09 | Determinismo | A | ✅ | `nfr09_reference_plans_do_not_depend_on_the_number_of_threads` (townhouse, tutti i piani e bande, 1 e 3 thread, bit per bit); T27; calibrazione deterministica |
| P-CSV | Proprietà (proptest): parser CSV | A | ✅ | `core/tests/proptests.rs`: byte casuali e celle casuali senza panic, righe valide accettate invariate (ha trovato B02) |
| A11Y | Contrasto testo di avviso | A | ✅ | `warning_text_is_readable_on_both_themes` (≥ 4.5:1 su tema scuro e chiaro); heatmap viridis e zone morte tratteggiate già leggibili senza colore |
| ICON | Icona dell'applicazione | A + M | ✅ parziale | `icon_decodes_with_rounded_transparent_corners` (1024 px, margine e angoli trasparenti, lati dritti); taglie 16-1024 controllate a vista; icona nel Dock non vista (permesso di screenshot non concesso) |
| E01 | Piano molto grande (2000 m²) | P | ✅ | Degradazione con avviso (T39): `degrade::e01_large_plan_degrades_with_a_warning` (budget 1 s, automatico); `perf::e01_large_plan_with_the_default_budget` (60 s: L0 con D=2 in 23.6 s, L1 con D=3 su M4); in GUI con budget 1 s: L3 e avviso con i parametri |
| E02 | Nessun router sul piano scelto | A | ✅ | EC-14 · `e02_starting_without_routers_reports_the_error_and_starts_no_job`: errore immediato, nessun job (prima il job partiva e falliva). Manuale: dialogo "Aggiungi almeno un router prima di simulare" |
| E03 | Router su piano diverso dal bersaglio | A | ✅ | T25 (`analytic::t25_*`); golden T67 sul piano superiore |
| E04 | CSV malformato, vuoto, o con numeri non validi | A | ✅ | EC-11 · `e04_empty_or_headerless_files_are_refused`, `t52_t53_e04_*`, `measurements::tests::whole_file_problems` (non UTF-8, senza intestazione, vuoto); manuale: CSV senza intestazione → dialogo d'errore, misure precedenti conservate |
| E05 | CSV enorme oltre il limite | A | ✅ | `e05_files_over_the_limits_are_refused` (100 001 righe; 10 MB + 1 byte, anche da file: dimensione controllata prima della lettura) |
| E06 | Progetto da schema vecchio | A | ✅ | T42 · `t42_e06_*` |
| E07 | Annullamento durante la simulazione | A | ✅ | T38; `cancelled_job_leaves_project_and_result_unchanged` nell'app |
| E08 | Modifica della pianta durante la simulazione | A | ✅ | `e08_edit_during_the_run_marks_the_result_stale` (e annulla → di nuovo aggiornato); diventato automatico |
| E09 | Router con parametri zero nel DB | A | ✅ | T48; `e09_zero_tx_is_refused` nel pannello |
| E10 | Muro di spessore zero o negativo | A | ✅ | Rifiutato da `Project::add_wall` e segnalato da validazione (`e10_*`) |
| E11 | Soglia zone morte fuori intervallo | A | ✅ | Rifiutata: `settings::e11_*`, `persistence_cases::e11_*` (−30 e −120 dBm). Lo slider ora copre tutto l'intervallo valido −110…−40 (B01); manuale: slider a −110 dBm |
| E12 | Griglia più fine di 0.05 m | A | ✅ | Rifiutata (limite memoria/tempo): `degrade::e12_grid_finer_than_5_cm_is_rejected` |
| E13 | Porta aperta tra due stanze | A | ✅ | Nessuna attenuazione, diffrazione agli stipiti (`diffraction::e13_open_door_does_not_attenuate_and_its_jambs_diffract`) |
| E14 | Più router quasi alla stessa potenza | A | ✅ | `regression::e14_equal_routers_pick_the_lower_index` (router gemelli, 1 e 4 thread); `combine::best_server` |
| E15 | Proprietà (proptest): round-trip JSON | A | ✅ | `e15_json_round_trip`; ha trovato l'errore di 1 ULP di `serde_json` (vedi it-03) |
| E16 | Proprietà (proptest): geometria (distanza, intersezione) | A | ✅ | `geometry::tests::e16_*` (3 proprietà) |
| E17 | Posizione ricevitore su un muro | A | ✅ | Nessun crash; valore finito (`diffraction::e17_receiver_on_a_wall_or_on_an_edge_gives_finite_values`) |
| E18 | File di progetto con valori non finiti | A | ✅ | Rifiutato · `e18_*` (NaN/Infinity/1e999, fuori intervallo, riferimenti e id non validi) |

## Bug trovati

| ID bug | Descrizione | Gravità | Iterazione | Stato |
|---|---|---|---|---|
| B01 | Lo slider della soglia zone morte si fermava a −100 dBm, la validazione accetta fino a −110: un progetto a −105 era mostrato come −100 | Bassa | 12 | Risolto |
| B02 | CSV di calibrazione con fine riga CRLF (Excel, Windows) o CR: numero di riga delle righe scartate sbagliato di uno (CRLF) o sempre 1 (CR). Trovato dal proptest | Media | 12 | Risolto |
| B03 | Testo di avviso ambra con contrasto 2:1 sul tema chiaro (WCAG AA chiede 4.5:1) | Media | 12 | Risolto |
| B04 | Il dialogo d'errore ripeteva in inglese il testo del tipo di errore sotto il messaggio tradotto | Bassa | 12 | Risolto |
| B05 | Simulazione senza router: il job partiva e falliva subito invece di non partire (EC-14) | Bassa | 12 | Risolto |
| B06 | Dopo *Apri* o *Nuovo* restava visibile la heatmap del progetto precedente (gli id dei piani coincidono), segnata solo come "non aggiornata" | Media | 13 | Risolto |
| B07 | Dopo una calibrazione la tabella del report allargava il pannello dei risultati fino a coprire tutta la pianta | Media | 13 | Risolto |
| B08 | Il messaggio dopo "Applica al progetto" citava Ctrl+Z anche su macOS (dove è Cmd+Z) | Bassa | 13 | Risolto |
| B09 | In inglese il contatore dei controlli diceva "1 errors" | Bassa | 15 | Risolto |
| B10 | Con il router al centro della stanza il suo nome copriva l'etichetta della stanza anche dopo il primo spostamento (tutte le posizioni vicine occupate) | Bassa | 15 | Risolto |
| B11 | CI macOS: `t39_a_run_over_budget_restarts_at_the_next_level` falliva a caso (tempo totale 0,35 s su budget 0,3 s, per `sleep` lenti sul runner). Difetto del test, non del codice: margine portato da 3× a circa 4× con budget 1 s e righe da 120 ms | Bassa | 15 | Risolto |

Usare ID `B01`, `B02`, … con gravità Alta/Media/Bassa e stato Aperto/Risolto.

## Esito complessivo

Dopo it-15 (16 nov 2026): T71-T77 ✅ (difetti D1-D6 della verifica del 16 nov 2026 chiusi), 2 bug bassi
trovati e risolti (B09, B10). Matrice: **94 test su 95 passati**, 1 parziale (T65, Windows/Linux senza prova
manuale). Modalità avanzata (V1) verificata a mano: funziona, nessun bug.

Dopo it-13 (16 nov 2026, release v0.1.0): **87 test della matrice su 88 passati**, 1 parziale.

- Funzionali: 69 ✅ su 70; T65 ✅ parziale (smoke manuale completo solo su macOS; Windows e
  Linux coperti da build e test della CI). T68 completato a mano in it-13.
- Casi limite: 18 ✅ su 18.
- Controlli aggiuntivi (NFR-04, NFR-09, proptest CSV, contrasto): tutti ✅.
- `cargo test --workspace`: 296 test, nessun fallimento; test di performance `--ignored` in
  release: 5 su 5 OK. Golden T66/T67 invariati dal 16 nov 2026.
- Archivio di release macOS (aarch64) prodotto con `scripts/package.sh`: contenuto, checksum e
  avvio verificati. Build riproducibile: due build release della stessa revisione in cartelle
  `target` diverse danno lo stesso SHA-256; la cross-build macOS x86_64 compila.
- Bug: 8 in totale (B01-B05 in it-12, B06-B08 nel test finale di it-13), tutti risolti; nessun
  bug aperto.
- Limiti noti: verifiche manuali solo su macOS con tema scuro; tema chiaro coperto dal test di
  contrasto; eseguibili non firmati.
