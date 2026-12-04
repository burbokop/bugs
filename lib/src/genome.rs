//! Layout of a bug chromosome: which genes encode what.

use std::ops::Range;

use crate::brain;

/// Genes encoding the brain (see [`brain::GENES_LEN`] for the layout inside).
pub const BRAIN: Range<usize> = 0..brain::GENES_LEN;

/// Genes encoding the body. Spare genes are reserved for future traits.
pub const BODY: Range<usize> = BRAIN.end..BRAIN.end + BODY_LEN;
const BODY_LEN: usize = 64;

/// Total number of genes in a chromosome.
pub const LEN: usize = BODY.end;

/// Absolute gene indices of body traits.
pub mod body {
    use std::ops::Range;

    use crate::resources::{RecipeId, Resource, RECIPE_COUNT};

    const START: usize = super::BODY.start;

    pub const MAX_AGE: usize = START;
    /// Max size: the capacity of the growth storage.
    pub const SIZE: usize = START + 1;
    /// Embryo growth at which birth happens, relative to the parent size.
    pub const BABY_CHARGE_CAPACITY_PER_SIZE: usize = START + 2;
    pub const VISION_RANGE: usize = START + 3;
    pub const COLOR: Range<usize> = START + 4..START + 7;
    /// Size a child is born with. Determines the number of twins.
    pub const NEWBORN_SIZE: usize = START + 7;
    /// Fraction of embryo charging that goes into embryo growth (the rest is provisions).
    pub const EMBRYO_GROWTH_SHARE: usize = START + 8;
    /// Composition of embryo provisions.
    pub const PROVISION: Range<usize> = START + 9..START + 9 + Resource::COUNT;
    /// Rate of consumption of each resource from food.
    pub const CONSUMPTION: Range<usize> = PROVISION.end..PROVISION.end + Resource::COUNT;
    /// Fraction of capacity above which a resource is expelled.
    pub const WASTE_THRESHOLD: Range<usize> = CONSUMPTION.end..CONSUMPTION.end + Resource::COUNT;
    /// Max rate of each recipe.
    pub const ENZYME: Range<usize> = WASTE_THRESHOLD.end..WASTE_THRESHOLD.end + RECIPE_COUNT;
    /// Strength of draining other bugs.
    pub const DRAIN: usize = ENZYME.end;
    /// One gene per body shape: the largest one wins (see [`crate::shape::BodyShape::ALL`]).
    pub const SHAPE: Range<usize> = DRAIN + 1..DRAIN + 1 + crate::shape::BodyShape::COUNT;
    /// One gene per decoration: the largest one wins (see [`crate::shape::Decoration::ALL`]).
    pub const DECORATION: Range<usize> = SHAPE.end..SHAPE.end + crate::shape::Decoration::COUNT;
    /// Body proportions: half width / half length is `2^gene` (clamped, see
    /// `bug::physiology::MAX_ASPECT_GENE`).
    pub const ASPECT: usize = DECORATION.end;
    /// First gene not used by any trait.
    pub const UNUSED_START: usize = ASPECT + 1;

    pub const fn provision(r: Resource) -> usize {
        PROVISION.start + r.index()
    }

    pub const fn consumption(r: Resource) -> usize {
        CONSUMPTION.start + r.index()
    }

    pub const fn waste_threshold(r: Resource) -> usize {
        WASTE_THRESHOLD.start + r.index()
    }

    pub const fn enzyme(recipe: RecipeId) -> usize {
        ENZYME.start + recipe
    }
}

/// Absolute gene index of the weight connecting brain `input` to hidden `neuron`.
pub const fn brain_l0_weight(neuron: usize, input: usize) -> usize {
    BRAIN.start + brain::l0_weight_gene(neuron, input)
}

/// Absolute gene index of the weight connecting hidden `neuron` to brain `output`.
pub const fn brain_l1_weight(output: usize, neuron: usize) -> usize {
    BRAIN.start + brain::l1_weight_gene(output, neuron)
}

pub const fn brain_l0_bias(neuron: usize) -> usize {
    BRAIN.start + brain::l0_bias_gene(neuron)
}

pub const fn brain_l1_bias(output: usize) -> usize {
    BRAIN.start + brain::l1_bias_gene(output)
}

/// What a gene encodes. Used to color genes in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneRegion {
    /// Weight of an input connection of hidden `neuron`.
    BrainL0Weight {
        neuron: usize,
    },
    /// Weight of an input connection of `output` neuron.
    BrainL1Weight {
        output: usize,
    },
    BrainL0Bias,
    BrainL1Bias,
    MaxAge,
    Size,
    BabyChargeCapacityPerSize,
    VisionRange,
    Color,
    NewbornSize,
    EmbryoGrowthShare,
    Provision,
    Consumption,
    WasteThreshold,
    Enzyme,
    Drain,
    Shape,
    Decoration,
    Aspect,
    Unused,
}

impl GeneRegion {
    pub fn of(index: usize) -> Self {
        if BRAIN.contains(&index) {
            let i = index - BRAIN.start;
            return if i < brain::L1_WEIGHTS_START {
                Self::BrainL0Weight {
                    neuron: (i - brain::L0_WEIGHTS_START) / brain::INPUT_SIZE,
                }
            } else if i < brain::L0_BIASES_START {
                Self::BrainL1Weight {
                    output: (i - brain::L1_WEIGHTS_START) / brain::HIDDEN_SIZE,
                }
            } else if i < brain::L1_BIASES_START {
                Self::BrainL0Bias
            } else {
                Self::BrainL1Bias
            };
        }
        match index {
            body::MAX_AGE => Self::MaxAge,
            body::SIZE => Self::Size,
            body::BABY_CHARGE_CAPACITY_PER_SIZE => Self::BabyChargeCapacityPerSize,
            body::VISION_RANGE => Self::VisionRange,
            i if body::COLOR.contains(&i) => Self::Color,
            body::NEWBORN_SIZE => Self::NewbornSize,
            body::EMBRYO_GROWTH_SHARE => Self::EmbryoGrowthShare,
            i if body::PROVISION.contains(&i) => Self::Provision,
            i if body::CONSUMPTION.contains(&i) => Self::Consumption,
            i if body::WASTE_THRESHOLD.contains(&i) => Self::WasteThreshold,
            i if body::ENZYME.contains(&i) => Self::Enzyme,
            body::DRAIN => Self::Drain,
            i if body::SHAPE.contains(&i) => Self::Shape,
            i if body::DECORATION.contains(&i) => Self::Decoration,
            body::ASPECT => Self::Aspect,
            _ => Self::Unused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_cover_layout() {
        assert_eq!(
            GeneRegion::of(brain_l0_weight(3, 5)),
            GeneRegion::BrainL0Weight { neuron: 3 }
        );
        assert_eq!(
            GeneRegion::of(brain_l1_weight(2, 7)),
            GeneRegion::BrainL1Weight { output: 2 }
        );
        assert_eq!(GeneRegion::of(brain_l0_bias(0)), GeneRegion::BrainL0Bias);
        assert_eq!(
            GeneRegion::of(brain_l1_bias(brain::OUTPUT_SIZE - 1)),
            GeneRegion::BrainL1Bias
        );
        assert_eq!(BRAIN.end, brain_l1_bias(brain::OUTPUT_SIZE - 1) + 1);
        assert_eq!(GeneRegion::of(body::MAX_AGE), GeneRegion::MaxAge);
        assert_eq!(GeneRegion::of(body::UNUSED_START), GeneRegion::Unused);
        assert_eq!(GeneRegion::of(body::DRAIN), GeneRegion::Drain);
        assert!(body::UNUSED_START <= LEN);
    }
}
