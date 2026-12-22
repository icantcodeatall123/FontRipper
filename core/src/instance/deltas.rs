//! How strongly each region of a variable font's design space applies at the chosen point.

use write_fonts::read::ReadError;
use write_fonts::read::tables::variations::ItemVariationStore;

use super::{Axis, ot_round};

/// One factor per axis the region uses, or `None` where the region has no effect.
///
/// The factors stay separate, and in tag order, because that is how fontTools multiplies them. Combining them first
/// changes the last bit of some products, which moves a point by a unit when it lands exactly between two.
pub struct Strength(Option<Vec<f64>>);

impl Strength {
    pub fn new(axes: &[Axis], tent: impl Fn(usize) -> (f64, f64, f64)) -> Self {
        let mut order: Vec<usize> = (0..axes.len()).collect();
        order.sort_by_key(|&index| axes[index].tag);
        let mut factors = Vec::new();
        for index in order {
            let (start, peak, end) = tent(index);
            let at = axes[index].normalized;
            if peak == 0.0 || at == peak {
                continue;
            }
            let malformed = start > peak || peak > end || (start < 0.0 && end > 0.0);
            if malformed || at <= start || at >= end {
                return Self(None);
            }
            factors.push(if at < peak { (at - start) / (peak - start) } else { (at - end) / (peak - end) });
        }
        Self(Some(factors))
    }

    pub fn applies(&self) -> bool {
        self.0.is_some()
    }

    pub fn scale(&self, delta: f64) -> f64 {
        self.0.as_ref().map_or(0.0, |factors| factors.iter().fold(delta, |scaled, factor| scaled * factor))
    }
}

/// Changes to kerning, anchors, carets, and font-wide metrics.
pub struct ItemDeltas<'a> {
    store: ItemVariationStore<'a>,
    strengths: Vec<Strength>,
}

impl<'a> ItemDeltas<'a> {
    pub fn new(store: ItemVariationStore<'a>, axes: &[Axis]) -> Result<Self, ReadError> {
        let mut strengths = Vec::new();
        for region in store.variation_region_list()?.variation_regions().iter() {
            let tents = region?.region_axes();
            strengths.push(Strength::new(axes, |index| match tents.get(index) {
                Some(tent) => (
                    f64::from(tent.start_coord().to_f32()),
                    f64::from(tent.peak_coord().to_f32()),
                    f64::from(tent.end_coord().to_f32()),
                ),
                None => (0.0, 0.0, 0.0),
            }));
        }
        Ok(Self { store, strengths })
    }

    pub fn exact(&self, outer: u16, inner: u16) -> f64 {
        let Some(Ok(data)) = self.store.item_variation_data().get(outer.into()) else {
            return 0.0;
        };
        if inner >= data.item_count() {
            return 0.0;
        }
        let regions = data.region_indexes().iter().map(|index| usize::from(index.get()));
        regions
            .zip(data.delta_set(inner))
            .filter_map(|(region, delta)| Some(self.strengths.get(region)?.scale(f64::from(delta))))
            .sum()
    }

    pub fn rounded(&self, outer: u16, inner: u16) -> i16 {
        ot_round(self.exact(outer, inner)) as i16
    }
}
