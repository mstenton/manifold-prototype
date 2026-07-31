//! The Frontend role (§4): measures, arranges, and paints. Trait only.

use manifold_vocab::CardSpec;

/// Realises CardSpecs in a medium (§4). What a glyph and a primary look
/// like is entirely this trait's business — nothing upstream of it
/// decides that.
pub trait Frontend {
    fn present(&self, cards: &[CardSpec]);
}
