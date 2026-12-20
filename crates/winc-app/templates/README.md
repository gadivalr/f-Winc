# Escritura académica en winx

Abre la paleta de comandos con **Ctrl+Mayús+P** o **F1** y busca **Plantilla**.
Elige [informe UdeC](informe_udec.tex), [informe](informe.tex), [tesis](tesis.tex) o [artículo](articulo.tex).
Cada plantilla se abre en una pestaña nueva. Guarda el archivo con extensión
`.tex` y compílalo con pdfLaTeX. Para actualizar el índice y las referencias,
usa latexmk o repite la compilación. Necesitas los paquetes de LaTeX para español
y las fuentes Latin Modern. La tesis es un modelo general que puedes adaptar a
las normas de tu universidad.

El **informe UdeC** sigue el formato del Departamento de Ingeniería Eléctrica:
edita tus datos en los `\newcommand` del inicio (asignatura, semestre, título,
autor, profesor y fecha). Usa Times, márgenes de 2,5 cm, numeración centrada al
pie y referencias IEEE. Si quieres incluir el logo, copia
`logos/logo_udec.pdf` o `logos/logo_udec.png` junto al `.tex`.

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

## Figuras

Guarda primero el archivo `.tex` y carga `\usepackage{graphicx}`.
Con **Ctrl+V**, una captura se guarda en `figuras/` junto al documento.
WinX genera una figura centrada al 80 % del ancho disponible y deja seleccionado
el pie de figura. Los nombres repetidos reciben un sufijo numérico.

También puedes copiar archivos PNG, JPG, JPEG o PDF. Si ya están en la carpeta
del documento o una subcarpeta y su ruta es compatible, se referencian directamente.
Las imágenes externas se copian a `figuras/` (hasta 64 MiB por archivo).

Dentro de `\includegraphics{}`, pegar una imagen inserta solo la ruta.
Al escribir `\includegraphics[width=\linewidth]{figuras/` se muestran las
opciones de esa carpeta. Acepta una sugerencia con **Tab** o **Enter**.
Las rutas se calculan desde el archivo abierto. En proyectos con capítulos en
subcarpetas, comprueba la ruta desde el archivo principal al compilar.

## Tablas estilo paper

1. Coloca el cursor en una línea vacía del código LaTeX. También puedes seleccionar
   varias filas de datos separados por tabulaciones, incluida la cabecera.
2. Busca **Tabla paper** en la paleta de comandos. Se abre un borrador Markdown
   en vista editable. Cambia el título y las celdas. Usa **Tab** para avanzar y
   el menú de la tabla para insertar filas o columnas y cambiar su alineación.
3. Ejecuta **Tabla paper** de nuevo desde el borrador o elige **Insertar tabla
   en LaTeX** en el submenú de tabla. La selección original se sustituye por el
   código generado. Puedes deshacerlo con **Ctrl+Z**.

Las plantillas incluyen `booktabs` para las tres reglas horizontales. En otros
documentos añade `\usepackage{booktabs}` al preámbulo para usar el mismo estilo.
Sin ese paquete se usan líneas simples. El contenido de las celdas se trata como
texto y se escapan los caracteres especiales de LaTeX.

Puedes actualizar la tabla desde la misma pestaña de borrador mientras el código
original no haya cambiado. La vinculación dura solo durante esa sesión.
