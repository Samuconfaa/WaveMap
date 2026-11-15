---
name: wavemap-iteration
description: Start or close a WaveMap RF iteration (it-XX). Reads docs/iterations/it-XX.md, creates the branch it-XX-<slug> from develop, prepares the task list, fills the log sections at the end and prepares the --no-ff merge. Use when the user says "procedi con l'iterazione N".
---

# wavemap-iteration

## Start
1. Read `CLAUDE.md`, `docs/spec.md`, `docs/architecture.md`, `docs/plan.md`, `docs/iterations/it-XX.md`.
2. `git checkout develop && git checkout -b it-XX-<slug>` (slug from the iteration file; never commit on `main`/`develop`).
3. Propose a short plan; build a task list from "Task dettagliati". Do not implement out-of-scope work: note it in "Note per l'iterazione successiva".

## Close
1. Run the `wavemap-quality-gate` skill.
2. Fill the log sections of `it-XX.md`: file creati/modificati, codice AI accettato/modificato, test eseguiti, problemi, correzioni, esito.
3. Update `docs/test-matrix.md`, `docs/prompt-log.md` (only significant prompts), `docs/api-notes.md` if data formats changed.
4. Commit (`tipo(scope): descrizione`, imperative, lowercase, no final period).
5. Merge only on user approval: `git checkout develop && git merge --no-ff it-XX-<slug>`.
6. Final report: plan, files, risks, suggested tests (matrix IDs).
