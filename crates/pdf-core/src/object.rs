//! Modello tipizzato degli oggetti PDF di base.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// Riferimento a un oggetto indiretto (`n g R`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reference {
    /// Numero dell'oggetto.
    pub object: u32,
    /// Generazione dell'oggetto.
    pub generation: u16,
}

impl Reference {
    /// Crea un riferimento a partire da numero e generazione.
    #[must_use]
    pub const fn new(object: u32, generation: u16) -> Self {
        Self { object, generation }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} R", self.object, self.generation)
    }
}

/// Nome PDF (`/Name`) con le sequenze `#xx` già decodificate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    pub(crate) const fn new(text: String) -> Self {
        Self(text)
    }

    /// Testo del nome, senza la barra iniziale.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Dizionario PDF che preserva l'ordine di inserimento delle chiavi.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dictionary {
    entries: Vec<(Name, Object)>,
}

impl Dictionary {
    pub(crate) const fn new(entries: Vec<(Name, Object)>) -> Self {
        Self { entries }
    }

    /// Valore associato a `key`; con chiavi duplicate vale l'ultima, come in PDF.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Object> {
        self.entries
            .iter()
            .rev()
            .find(|(name, _)| name.as_str() == key)
            .map(|(_, value)| value)
    }

    /// Numero di coppie chiave/valore.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` se il dizionario non ha coppie.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Itera sulle coppie nell'ordine del documento.
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Object)> {
        self.entries.iter().map(|(name, value)| (name, value))
    }

    pub(crate) fn extend_missing(&mut self, other: &Self) {
        for (name, value) in other.iter() {
            if self.get(name.as_str()).is_none() {
                self.entries.push((name.clone(), value.clone()));
            }
        }
    }
}

/// Stream PDF: dizionario, byte grezzi letti dal file e dati decodificati.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// Dizionario dello stream, con `/Length` e `/Filter` originali.
    pub dict: Dictionary,
    /// Byte letti tra `stream` e `endstream`, prima dei filtri.
    pub raw: Vec<u8>,
    /// Byte dopo l'applicazione dei filtri supportati.
    pub data: Vec<u8>,
}

impl Stream {
    /// Payload decodificato.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Dizionario dello stream.
    #[must_use]
    pub fn dict(&self) -> &Dictionary {
        &self.dict
    }
}

/// Oggetto PDF di base.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    /// `null`.
    Null,
    /// `true` o `false`.
    Bool(bool),
    /// Intero (64 bit, copre i limiti pratici dei PDF).
    Integer(i64),
    /// Numero reale.
    Real(f64),
    /// Nome `/Nome`.
    Name(Name),
    /// Stringa letterale o esadecimale, già ridotta a byte.
    String(Vec<u8>),
    /// Array.
    Array(Vec<Object>),
    /// Dizionario.
    Dictionary(Dictionary),
    /// Riferimento a un oggetto indiretto.
    Reference(Reference),
    /// Stream con dati grezzi e decodificati.
    Stream(Stream),
}

impl Object {
    /// Riferimento contenuto, se l'oggetto è un `Reference`.
    #[must_use]
    pub fn as_reference(&self) -> Option<Reference> {
        match self {
            Self::Reference(reference) => Some(*reference),
            _ => None,
        }
    }

    /// Intero contenuto, se l'oggetto è un `Integer`.
    #[must_use]
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// Dizionario contenuto, se l'oggetto è un `Dictionary`.
    #[must_use]
    pub fn as_dictionary(&self) -> Option<&Dictionary> {
        match self {
            Self::Dictionary(dictionary) => Some(dictionary),
            _ => None,
        }
    }

    /// Stream contenuto, se l'oggetto è uno `Stream`.
    #[must_use]
    pub fn as_stream(&self) -> Option<&Stream> {
        match self {
            Self::Stream(stream) => Some(stream),
            _ => None,
        }
    }

    /// Nome contenuto, se l'oggetto è un `Name`.
    #[must_use]
    pub fn as_name(&self) -> Option<&Name> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    /// Array contenuto, se l'oggetto è un `Array`.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }
}
