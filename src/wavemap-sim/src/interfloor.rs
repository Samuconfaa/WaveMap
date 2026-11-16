//! Inter-floor propagation: slab loss and 3D distance.
//!
//! The router is projected onto the receiver's floor plan (the 2D rays use the receiver
//! floor's walls) and the slabs between the two levels are added as flat losses. Coarse by
//! design: the error is larger than for same-floor links (see `docs/architecture.md`).

use wavemap_core::Material;
use wavemap_core::model::FloorId;

/// Vertical description of one floor: elevation and the slab *below* it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorLevel {
    /// Floor id.
    pub id: FloorId,
    /// Floor level above ground (m).
    pub elevation_m: f64,
    /// Material of the slab below this floor.
    pub slab: Material,
}

/// Sum of the losses of every slab between `from` and `to` (in either direction). A slab
/// belongs to the floor above it, so going from floor A up to floor B crosses the slabs of all
/// floors with `elevation in (elevation(A), elevation(B)]`. Unknown floors give 0.
pub fn slab_loss_db(
    levels: &[FloorLevel],
    from: FloorId,
    to: FloorId,
    loss_db: impl Fn(Material) -> f64,
) -> f64 {
    let find = |id: FloorId| levels.iter().find(|l| l.id == id).map(|l| l.elevation_m);
    let (Some(e_from), Some(e_to)) = (find(from), find(to)) else {
        return 0.0;
    };
    let (lo, hi) = if e_from <= e_to {
        (e_from, e_to)
    } else {
        (e_to, e_from)
    };
    const TOL: f64 = 1e-9;
    levels
        .iter()
        .filter(|l| l.elevation_m > lo + TOL && l.elevation_m <= hi + TOL)
        .map(|l| loss_db(l.slab))
        .sum()
}

/// 3D distance from a horizontal distance and a height difference.
pub fn distance_3d_m(horizontal_m: f64, dz_m: f64) -> f64 {
    horizontal_m.hypot(dz_m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels() -> Vec<FloorLevel> {
        vec![
            FloorLevel {
                id: FloorId(1),
                elevation_m: 0.0,
                slab: Material::ReinforcedConcrete,
            },
            FloorLevel {
                id: FloorId(2),
                elevation_m: 3.0,
                slab: Material::Wood,
            },
            FloorLevel {
                id: FloorId(3),
                elevation_m: 6.0,
                slab: Material::Brick,
            },
        ]
    }

    fn loss(m: Material) -> f64 {
        match m {
            Material::Wood => 6.0,
            Material::Brick => 12.0,
            _ => 99.0,
        }
    }

    #[test]
    fn same_floor_crosses_nothing() {
        assert_eq!(slab_loss_db(&levels(), FloorId(2), FloorId(2), loss), 0.0);
    }

    #[test]
    fn adjacent_floors_cross_the_upper_slab_in_both_directions() {
        assert_eq!(slab_loss_db(&levels(), FloorId(1), FloorId(2), loss), 6.0);
        assert_eq!(slab_loss_db(&levels(), FloorId(2), FloorId(1), loss), 6.0);
    }

    #[test]
    fn two_floors_apart_add_two_slabs() {
        assert_eq!(slab_loss_db(&levels(), FloorId(1), FloorId(3), loss), 18.0);
    }

    #[test]
    fn unknown_floor_is_zero() {
        assert_eq!(slab_loss_db(&levels(), FloorId(1), FloorId(9), loss), 0.0);
    }

    #[test]
    fn hypotenuse() {
        assert!((distance_3d_m(3.0, 4.0) - 5.0).abs() < 1e-12);
    }
}
