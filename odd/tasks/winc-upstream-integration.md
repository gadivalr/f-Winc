# Integrar Winc propio con upstream/dev

Objetivo: actualizar la rama propia de Winc con el código oficial sin publicar los cambios en el repositorio oficial.
Rama de integración: `integration/sync-winc-v0.2.441-upstream-dev`; respaldo: `backup/sync-winc-v0.2.441-pre-upstream`.
Estrategia de entrega: únicamente `origin` (fork privado); nunca hacer push a `upstream`. Runner: Cargo (`cargo fmt`, `cargo check`, `cargo test`).

## Specs

1. **S1 — Visibilidad y destino:** el usuario dijo: "no quiero q vean esos cambios, tbh, solo quiero que mi proyecto mi rama, vaya actualizada con las nuevas actualización del proyecto oficial". La integración no debe hacer push a `upstream` ni crear un Pull Request al repositorio oficial.
2. **S2 — Punto de rollback:** el usuario dijo: "hace eso una rama de resplado y una de integración". Debe existir una rama de respaldo que preserve el HEAD previo de `sync/winc-v0.2.441` y una rama de integración separada basada en `origin/dev` ya sincronizado con `upstream/dev`.
3. **S3 — Integración semántica:** conservar las funcionalidades propias de la rama `sync/winc-v0.2.441` y adoptar la arquitectura, correcciones y cambios del oficial donde ambos tocaron las mismas líneas; resolver los conflictos archivo por archivo, sin aplicar globalmente `-X ours` ni `-X theirs`.
4. **S4 — Verificación y entrega:** la rama integrada debe pasar comprobaciones aplicables de formato, compilación y tests. Solo después de verificarla se actualizará `sync/winc-v0.2.441` en `origin`; la rama de respaldo debe permanecer disponible hasta el cierre.

## Tasks

- **T1 — S1, S2 — parent — done:** crear `backup/sync-winc-v0.2.441-pre-upstream` y `integration/sync-winc-v0.2.441-upstream-dev`; commit: `b9d3d7bb`.
- **T2 — S3 — parent + bounded workers — in_progress:** incorporar `sync/winc-v0.2.441` sobre `origin/dev` y resolver semánticamente los conflictos; commit: pending.
- **T3 — S4 — parent — pending:** ejecutar formato, check focalizado/workspace y tests aplicables; commit: pending.
- **T4 — S1, S4 — parent — pending:** actualizar `sync/winc-v0.2.441` en `origin` y conservar el respaldo; commit: pending.

## Log

- **L1 — 2026-07-18:** "no quiero q vean esos cambios, tbh, solo quiero que mi proyecto mi rama, vaya actualizada con las nuevas actualización del proyecto oficial".
- **L2 — 2026-07-18:** "hace eso una rama de resplado y una de integración".
- **L3 — 2026-07-18:** se creó `backup/sync-winc-v0.2.441-pre-upstream` en `a01ec6fe` y `integration/sync-winc-v0.2.441-upstream-dev` en `04fbc654` (`origin/dev`, igual a `upstream/dev` en el momento del fetch). La rama original quedó intacta. Riesgo: item 3 (contratos y código compartido entre la customization y los refactors oficiales).
