//! Limiti anti-bomba applicati dal parser.

/// Limiti configurabili che il parser applica mentre accumula: un oggetto non
/// può crescere oltre il budget dichiarato, qualunque sia il tipo incontrato.
///
/// I default sono pensati per documenti comuni; un chiamante che si fida
/// dell'input può alzarli, uno che non si fida deve abbassarli.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Numero massimo di oggetti indiretti in uso.
    pub max_objects: usize,
    /// Numero massimo di entry lette da una o più sezioni xref.
    pub max_xref_entries: usize,
    /// Dimensione massima, in byte, del testo di un singolo oggetto.
    pub max_object_size: usize,
    /// Dimensione massima, in byte, di uno stream dopo la decodifica.
    pub max_stream_size: usize,
    /// Profondità massima di annidamento di array e dizionari.
    pub max_nesting_depth: usize,
    /// Numero massimo di sezioni xref seguite tramite `/Prev`.
    pub max_prev_iterations: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_objects: 65_536,
            max_xref_entries: 65_536,
            max_object_size: 2 * 1024 * 1024,
            max_stream_size: 32 * 1024 * 1024,
            max_nesting_depth: 32,
            max_prev_iterations: 16,
        }
    }
}
