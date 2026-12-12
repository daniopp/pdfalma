//! Documento PDF: header, oggetti indiretti e trailer.

use crate::limits::Limits;
use crate::object::{Dictionary, Object, Reference};
use crate::{check_header, parser, writer, xref, Error, HeaderVersion};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Documento PDF aperto in memoria.
///
/// `Document::parse` parsa tutto in modo eager e applica i [`Limits`]:
/// nessuna operazione successiva può quindi allocare oltre i limiti.
#[derive(Debug)]
pub struct Document {
    header: HeaderVersion,
    objects: BTreeMap<Reference, Object>,
    trailer: Dictionary,
    root: Reference,
}

impl Document {
    /// Parsa un documento PDF completo (header, xref, oggetti e trailer).
    ///
    /// # Errors
    ///
    /// Restituisce [`Error::LimitExceeded`] se l'input supera i [`Limits`],
    /// gli errori di sintassi/xref e [`Error::Encrypted`] per documenti cifrati.
    pub fn parse(data: &[u8], limits: Limits) -> Result<Self, Error> {
        let header = check_header(data)?;
        let (entries, trailer) = xref::load(data, &limits)?;

        if entries.len() > limits.max_objects {
            return Err(Error::LimitExceeded);
        }
        if trailer.get("Encrypt").is_some() {
            return Err(Error::Encrypted);
        }

        let mut objects = BTreeMap::new();
        for (reference, offset) in entries {
            let object = parser::parse_indirect(data, offset, reference, &limits)?;
            objects.insert(reference, object);
        }

        let root = trailer
            .get("Root")
            .and_then(Object::as_reference)
            .ok_or(Error::MissingRoot)?;
        if !objects.contains_key(&root) {
            return Err(Error::MissingObject);
        }

        Ok(Self {
            header,
            objects,
            trailer,
            root,
        })
    }

    /// Versione dichiarata dall'header.
    #[must_use]
    pub const fn version(&self) -> HeaderVersion {
        self.header
    }

    /// Serializza il documento in un PDF autonomo con xref classica.
    ///
    /// L'output è deterministico e indipendente dall'input originale: gli
    /// stream conservano i byte grezzi e il trailer perde `Size`, `Prev`,
    /// `XRefStm` ed `Encrypt`.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        writer::to_bytes(self)
    }

    /// Numero di oggetti indiretti in uso.
    #[must_use]
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// Oggetto indiretto, se presente nel documento.
    #[must_use]
    pub fn get_object(&self, reference: Reference) -> Option<&Object> {
        self.objects.get(&reference)
    }

    /// Riferimento contenuto in `/Root` del trailer.
    #[must_use]
    pub const fn trailer_root(&self) -> Option<Reference> {
        Some(self.root)
    }

    /// Trailer fuso lungo la catena `/Prev`.
    #[must_use]
    pub fn trailer(&self) -> &Dictionary {
        &self.trailer
    }

    pub(crate) const fn header(&self) -> HeaderVersion {
        self.header
    }

    pub(crate) fn objects(&self) -> &BTreeMap<Reference, Object> {
        &self.objects
    }

    pub(crate) fn trailer_dictionary(&self) -> &Dictionary {
        &self.trailer
    }

    pub(crate) const fn root(&self) -> Reference {
        self.root
    }
}
