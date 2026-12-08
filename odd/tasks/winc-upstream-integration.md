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

- **T1 — S1, S2 — parent — done:** crear `backup/sync-winc-v0.2.441-pre-upstream` y `integration/sync-winc-v0.2.441-upstream-dev`; commit: `f92ed431`.
- **T2 — S3 — parent + bounded workers — done:** incorporar `sync/winc-v0.2.441` sobre `origin/dev` y resolver semánticamente los conflictos; 23/23 conflictos resueltos, sin marcadores y con `cargo metadata` válido; commit: pending.
- **T3 — S4 — parent — in_progress:** ejecutar formato, check focalizado/workspace y tests aplicables; commit: pending.
- **T4 — S1, S4 — parent — pending:** actualizar `sync/winc-v0.2.441` en `origin` y conservar el respaldo; commit: pending.

## Log

- **L1 — 2026-12-08:** "no quiero q vean esos cambios, tbh, solo quiero que mi proyecto mi rama, vaya actualizada con las nuevas actualización del proyecto oficial".
- **L2 — 2026-12-08:** "hace eso una rama de resplado y una de integración".
- **L3 — 2026-12-08:** se creó `backup/sync-winc-v0.2.441-pre-upstream` en `a01ec6fe` y `integration/sync-winc-v0.2.441-upstream-dev` en `04fbc654` (`origin/dev`, igual a `upstream/dev` en el momento del fetch). La rama original quedó intacta. Riesgo: item 3 (contratos y código compartido entre la customization y los refactors oficiales).
- **L4 — 2026-12-08:** merge sin commit de `sync/winc-v0.2.441` sobre `origin/dev`: 23 archivos en conflicto; la resolución semántica quedó asignada a T2.
- **L5 — 2026-12-08:** "solo trabaja en nuestro fork". Confirmación: todo push se limitará a `origin` (`gadivalr/f-Winc`); queda prohibido publicar en `upstream` o abrir un PR oficial.
- **L6 — 2026-12-08:** T2 quedó dividida en cuatro grupos de resolución con superficies disjuntas: app/keymap/layout, config/editor tree, i18n/typeset y README. Ningún worker tiene autoridad para commit, stage, push, fetch o modificar remotos.
- **L7 — 2026-12-08:** los cuatro workers y el explorer fallaron por una limitación de capacidad/proceso antes de producir cambios (los workers con 0 llamadas). Se confirmó que los 23 conflictos siguen intactos; el parent retoma la resolución local sin cambiar el alcance ni publicar en `upstream`.
- **L8 — 2026-12-08:** con el triage semántico recuperado, se resolvieron y validaron sin marcadores `README.md`, `README.zh-CN.md`, los cuatro catálogos i18n y `crates/winc-typeset/src/lib.rs`; quedaron stageados, reduciendo los conflictos sin resolver de 23 a 16. La resolución app, config/tree y math/tests se divide en tres unidades disjuntas en curso.
- **L9 — 2026-12-08:** se resolvieron los 16 conflictos restantes archivo por archivo. Se conservaron `SaveAll` y `ExportPdf`, `PdfPageSize`/`PdfPageNumber`, `SplitPosition`, metadata del árbol y filtrado de ocultos, y las suites propias de math; el código movido por el upstream se adapto a sus módulos nuevos (`title/group/list/english`, `settings/*`, `layout/settings/controls`). `cargo fmt --all` y `git diff --check` pasan; Cargo metadata es válido.
