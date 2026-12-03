//! Escribir archivos PDF: los objetos, el índice cruzado y el tráiler.
//!
//! El PDF se arma entero en memoria: cada objeto ocupa un lugar en un vector y el índice
//! cruzado se escribe al final, con la posición de cada objeto ya conocida.

// El índice cruzado se escribe línea a línea: el salto va dentro del formato.
#![allow(clippy::write_with_newline, reason = "el índice cruzado va una entrada por línea")]

use std::fmt::Write as _;

/// Un archivo PDF en construcción.
pub(crate) struct Writer {
    /// El archivo entero, con los objetos ya escritos.
    bytes: Vec<u8>,
    /// La posición de cada objeto en `bytes`, en el orden en que se escribieron.
    offsets: Vec<usize>,
    /// La raíz del catálogo (el objeto 1).
    catalog: usize,
    /// El árbol de páginas (el objeto 2).
    pages: usize,
}

impl Writer {
    /// Crea un PDF con el catálogo y el árbol de páginas vacíos.
    pub(crate) fn new() -> Writer {
        let mut writer = Writer {
            bytes: Vec::new(),
            offsets: Vec::new(),
            catalog: 0,
            pages: 0,
        };
        writer.bytes.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
        // El catálogo y el árbol de páginas se reservan como los dos primeros objetos.
        writer.offsets.push(0);
        writer.offsets.push(0);
        writer.catalog = 1;
        writer.pages = 2;
        writer
    }

    /// Devuelve el número del próximo objeto.
    pub(crate) fn next_id(&self) -> usize {
        self.offsets.len() + 1
    }

    /// Escribe un objeto indirecto con su contenido y devuelve su número.
    pub(crate) fn object(&mut self, body: &str) -> usize {
        let id = self.next_id();
        self.offsets.push(self.bytes.len());
        let mut head = String::new();
        let _ = write!(head, "{id} 0 obj\n{body}\nendobj\n");
        self.bytes.extend_from_slice(head.as_bytes());
        id
    }

    /// Escribe un objeto indirecto cuyo contenido es un flujo y devuelve su número.
    pub(crate) fn stream(&mut self, data: &[u8]) -> usize {
        let id = self.next_id();
        self.offsets.push(self.bytes.len());
        let mut head = String::new();
        let _ = write!(head, "{id} 0 obj\n<< /Length {} >>\nstream\n", data.len());
        self.bytes.extend_from_slice(head.as_bytes());
        self.bytes.extend_from_slice(data);
        self.bytes.extend_from_slice(b"\nendstream\nendobj\n");
        id
    }

    /// Escribe un objeto indirecto cuyo contenido es un flujo comprimido con Flate.
    pub(crate) fn flate_stream(&mut self, data: &[u8]) -> usize {
        self.stream_with_extra(data, "")
    }

    /// Escribe un objeto indirecto cuyo contenido es un flujo comprimido con Flate, con
    /// `extra` como claves más del diccionario (p. ej. `/Length1`).
    pub(crate) fn stream_with_extra(&mut self, data: &[u8], extra: &str) -> usize {
        let id = self.next_id();
        self.offsets.push(self.bytes.len());
        let packed = compress(data);
        let mut head = String::new();
        let _ = write!(
            head,
            "{id} 0 obj\n<< /Length {} /Filter /FlateDecode{extra} >>\nstream\n",
            packed.len()
        );
        self.bytes.extend_from_slice(head.as_bytes());
        self.bytes.extend_from_slice(&packed);
        self.bytes.extend_from_slice(b"\nendstream\nendobj\n");
        id
    }

    /// Añade una página al árbol de páginas y devuelve el número del objeto de la página.
    ///
    /// `body` es el contenido de la página: sus recursos y su flujo de dibujo.
    pub(crate) fn page(&mut self, body: &str) -> usize {
        let id = self.next_id();
        self.offsets.push(self.bytes.len());
        let mut page = String::new();
        let _ = write!(
            page,
            "{id} 0 obj\n<< /Type /Page /Parent {} 0 R {body} >>\nendobj\n",
            self.pages
        );
        self.bytes.extend_from_slice(page.as_bytes());
        id
    }

    /// Cierra el PDF: escribe el catálogo, el árbol de páginas, el índice cruzado y el
    /// tráiler, y devuelve los bytes del archivo.
    pub(crate) fn finish(mut self, kids: &[usize]) -> Vec<u8> {
        // El catálogo.
        self.offsets[self.catalog - 1] = self.bytes.len();
        let mut catalog = String::new();
        let _ = write!(
            catalog,
            "{} 0 obj\n<< /Type /Catalog /Pages {} 0 R >>\nendobj\n",
            self.catalog, self.pages
        );
        self.bytes.extend_from_slice(catalog.as_bytes());
        // El árbol de páginas.
        self.offsets[self.pages - 1] = self.bytes.len();
        let mut pages = String::new();
        let _ = write!(pages, "{} 0 obj\n<< /Type /Pages /Kids [", self.pages);
        for kid in kids {
            let _ = write!(pages, "{kid} 0 R ");
        }
        let _ = write!(
            pages,
            "] /Count {} >>\nendobj\n",
            kids.len()
        );
        self.bytes.extend_from_slice(pages.as_bytes());
        // El índice cruzado.
        let start = self.bytes.len();
        let mut xref = String::new();
        // La primera entrada es la libre (el objeto 0), luego viene uno por cada objeto.
        let _ = write!(xref, "xref\n0 {}\n", self.offsets.len() + 1);
        let _ = write!(xref, "0000000000 65535 f \n");
        for offset in &self.offsets {
            let _ = write!(xref, "{offset:010} 00000 n \n");
        }
        let _ = write!(
            xref,
            "trailer\n<< /Size {} /Root {} 0 R >>\nstartxref\n{start}\n%%EOF\n",
            self.offsets.len() + 1,
            self.catalog
        );
        self.bytes.extend_from_slice(xref.as_bytes());
        self.bytes
    }
}

/// Comprime `data` con Flate (zlib).
fn compress(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 8)
}
