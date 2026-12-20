# Escritura académica en winx

Abre la paleta de comandos con **Ctrl+Mayús+P** o **F1** y busca **Plantilla**.
Elige [informe](informe.tex), [tesis](tesis.tex) o [artículo](articulo.tex).
Cada plantilla se abre en una pestaña nueva. Guarda el archivo con extensión
`.tex` y compílalo con pdfLaTeX. Para actualizar el índice y las referencias,
usa latexmk o repite la compilación. Necesitas los paquetes de LaTeX para español
y las fuentes Latin Modern. La tesis es un modelo general que puedes adaptar a
las normas de tu universidad.

## Corrector ortográfico

Winx revisa el texto cercano a la vista en archivos LaTeX, Markdown y de texto
plano. Haz clic derecho en una palabra subrayada para sustituirla o ignorarla
en esa ventana. Puedes deshacer la sustitución con **Ctrl+Z**. Busca
**Corrector** en la paleta para activar o desactivar la revisión en la ventana.

El corrector funciona localmente. Instala `hunspell` y un diccionario
`es_CL` (preferido) o `es_ES`. En Linux puedes copiar los archivos
`.aff` y `.dic` del [diccionario español de LibreOffice](https://github.com/LibreOffice/dictionaries/tree/master/es)
a `~/.local/share/hunspell/`. Comprueba que
`echo ortografia | hunspell -a -i UTF-8 -d es_CL` sugiera «ortografía».
Si el corrector se desactivó al faltar el diccionario, vuelve a activarlo desde la paleta.

La revisión omite comandos y fórmulas comunes, bloques de código y direcciones web.
Las macros personalizadas y algunos nombres propios pueden generar avisos.
