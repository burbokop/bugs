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

    const START: usize = super::BODY.start;

    pub const MAX_AGE: usize = START;
    pub const SIZE: usize = START + 1;
    pub const BABY_CHARGE_CAPACITY_PER_SIZE: usize = START + 2;
    pub const VISION_RANGE: usize = START + 3;
    pub const COLOR: Range<usize> = START + 4..START + 7;
    /// First gene not used by any trait.
    pub const UNUSED_START: usize = COLOR.end;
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
        assert!(body::UNUSED_START <= LEN);
    }
}
