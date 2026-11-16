//! Bands, materials and the configurable attenuation / reflection / slab tables.
//!
//! Default values come from `docs/architecture.md` (indicative; reference for consultation:
//! ITU-R P.2040). They are meant to be refined by calibration.

use serde::{Deserialize, Serialize};

use crate::error::{ValidationError, check_range};

/// Wi-Fi frequency band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Band {
    /// 2.4 GHz band.
    Ghz2_4,
    /// 5 GHz band.
    Ghz5,
}

impl Band {
    /// All supported bands, in table order.
    pub const ALL: [Band; 2] = [Band::Ghz2_4, Band::Ghz5];

    /// Index into per-band arrays.
    pub const fn index(self) -> usize {
        match self {
            Band::Ghz2_4 => 0,
            Band::Ghz5 => 1,
        }
    }

    /// Default centre frequency used by the propagation model.
    pub const fn default_frequency_ghz(self) -> f64 {
        match self {
            Band::Ghz2_4 => 2.45,
            Band::Ghz5 => 5.5,
        }
    }
}

/// A value for each supported band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PerBand<T> {
    /// Value at 2.4 GHz.
    pub ghz2_4: T,
    /// Value at 5 GHz.
    pub ghz5: T,
}

impl<T: Copy> PerBand<T> {
    /// Same value on both bands.
    pub const fn splat(v: T) -> Self {
        Self { ghz2_4: v, ghz5: v }
    }

    /// Value for `band`.
    pub fn get(&self, band: Band) -> T {
        match band {
            Band::Ghz2_4 => self.ghz2_4,
            Band::Ghz5 => self.ghz5,
        }
    }

    /// Sets the value for `band`.
    pub fn set(&mut self, band: Band, v: T) {
        match band {
            Band::Ghz2_4 => self.ghz2_4 = v,
            Band::Ghz5 => self.ghz5 = v,
        }
    }
}

/// Wall / opening / slab material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Material {
    /// Plasterboard.
    Drywall,
    /// Brick.
    Brick,
    /// Reinforced concrete.
    ReinforcedConcrete,
    /// Glass.
    Glass,
    /// Wood.
    Wood,
}

impl Material {
    /// All materials, in table order.
    pub const ALL: [Material; 5] = [
        Material::Drywall,
        Material::Brick,
        Material::ReinforcedConcrete,
        Material::Glass,
        Material::Wood,
    ];

    /// Index into per-material arrays.
    pub const fn index(self) -> usize {
        match self {
            Material::Drywall => 0,
            Material::Brick => 1,
            Material::ReinforcedConcrete => 2,
            Material::Glass => 3,
            Material::Wood => 4,
        }
    }

    /// Default thickness for new walls of this material.
    pub const fn default_thickness_cm(self) -> f64 {
        match self {
            Material::Drywall => 10.0,
            Material::Brick => 12.0,
            Material::ReinforcedConcrete => 20.0,
            Material::Glass => 1.0,
            Material::Wood => 4.0,
        }
    }

    /// i18n key of the material name.
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Material::Drywall => "material.drywall",
            Material::Brick => "material.brick",
            Material::ReinforcedConcrete => "material.reinforced_concrete",
            Material::Glass => "material.glass",
            Material::Wood => "material.wood",
        }
    }
}

/// Upper bound accepted for any attenuation / loss entry (sanity limit).
const MAX_LOSS_DB: f64 = 100.0;

/// Transmission attenuation in dB per cm of material, per band.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttenuationTable {
    entries: [PerBand<f64>; 5],
}

impl Default for AttenuationTable {
    fn default() -> Self {
        let e = |a, b| PerBand { ghz2_4: a, ghz5: b };
        Self {
            // Order: see `Material::index`.
            entries: [
                e(0.30, 0.40),
                e(0.70, 1.00),
                e(1.00, 1.40),
                e(3.00, 4.00),
                e(0.40, 0.60),
            ],
        }
    }
}

impl AttenuationTable {
    /// Attenuation in dB/cm for `material` at `band`.
    pub fn get_db_per_cm(&self, material: Material, band: Band) -> f64 {
        self.entries[material.index()].get(band)
    }

    /// Sets the attenuation after validating it (finite, in `[0, 100]`).
    pub fn set_db_per_cm(
        &mut self,
        material: Material,
        band: Band,
        value: f64,
    ) -> Result<(), ValidationError> {
        check_range("attenuation_db_per_cm", value, 0.0, MAX_LOSS_DB)?;
        self.entries[material.index()].set(band, value);
        Ok(())
    }

    /// Checks every entry (finite, `0..=100`). Needed after deserialisation.
    pub fn validate(&self) -> Result<(), ValidationError> {
        self.entries
            .iter()
            .flat_map(|e| [e.ghz2_4, e.ghz5])
            .try_for_each(|v| check_range("attenuation_db_per_cm", v, 0.0, MAX_LOSS_DB))
    }
}

/// Reflection loss in dB per material (band independent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReflectionTable {
    entries: [f64; 5],
}

impl Default for ReflectionTable {
    fn default() -> Self {
        Self {
            entries: [10.0, 8.0, 6.0, 8.0, 10.0],
        }
    }
}

impl ReflectionTable {
    /// Reflection loss in dB for `material`.
    pub fn get_db(&self, material: Material) -> f64 {
        self.entries[material.index()]
    }

    /// Sets the reflection loss after validating it (finite, in `[0, 100]`).
    pub fn set_db(&mut self, material: Material, value: f64) -> Result<(), ValidationError> {
        check_range("reflection_loss_db", value, 0.0, MAX_LOSS_DB)?;
        self.entries[material.index()] = value;
        Ok(())
    }

    /// Checks every entry (finite, `0..=100`).
    pub fn validate(&self) -> Result<(), ValidationError> {
        self.entries
            .iter()
            .try_for_each(|v| check_range("reflection_loss_db", *v, 0.0, MAX_LOSS_DB))
    }
}

/// Loss in dB for crossing one floor slab of a given material, per band.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlabTable {
    entries: [PerBand<f64>; 5],
}

impl Default for SlabTable {
    fn default() -> Self {
        let e = |a, b| PerBand { ghz2_4: a, ghz5: b };
        Self {
            entries: [
                e(4.0, 6.0),
                e(12.0, 16.0),
                e(18.0, 24.0),
                e(8.0, 12.0),
                e(6.0, 9.0),
            ],
        }
    }
}

impl SlabTable {
    /// Slab loss in dB for `material` at `band`.
    pub fn get_db(&self, material: Material, band: Band) -> f64 {
        self.entries[material.index()].get(band)
    }

    /// Sets the slab loss after validating it (finite, in `[0, 100]`).
    pub fn set_db(
        &mut self,
        material: Material,
        band: Band,
        value: f64,
    ) -> Result<(), ValidationError> {
        check_range("slab_loss_db", value, 0.0, MAX_LOSS_DB)?;
        self.entries[material.index()].set(band, value);
        Ok(())
    }

    /// Checks every entry (finite, `0..=100`).
    pub fn validate(&self) -> Result<(), ValidationError> {
        self.entries
            .iter()
            .flat_map(|e| [e.ghz2_4, e.ghz5])
            .try_for_each(|v| check_range("slab_loss_db", v, 0.0, MAX_LOSS_DB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T09: 5 materials x 2 bands, all present, finite and non-negative.
    #[test]
    fn t09_default_tables_are_complete_and_valid() {
        let (att, refl, slab) = (
            AttenuationTable::default(),
            ReflectionTable::default(),
            SlabTable::default(),
        );
        assert!(att.validate().is_ok() && refl.validate().is_ok() && slab.validate().is_ok());
        for m in Material::ALL {
            assert!(refl.get_db(m) >= 0.0);
            for b in Band::ALL {
                assert!(att.get_db_per_cm(m, b).is_finite() && att.get_db_per_cm(m, b) >= 0.0);
                assert!(slab.get_db(m, b).is_finite() && slab.get_db(m, b) >= 0.0);
            }
        }
    }

    #[test]
    fn defaults_match_architecture_table() {
        let att = AttenuationTable::default();
        assert_eq!(att.get_db_per_cm(Material::Brick, Band::Ghz5), 1.00);
        assert_eq!(att.get_db_per_cm(Material::Glass, Band::Ghz2_4), 3.00);
        assert_eq!(
            SlabTable::default().get_db(Material::ReinforcedConcrete, Band::Ghz5),
            24.0
        );
        assert_eq!(ReflectionTable::default().get_db(Material::Wood), 10.0);
    }

    /// T13: negative or NaN values are rejected.
    #[test]
    fn t13_invalid_values_are_rejected() {
        let mut att = AttenuationTable::default();
        assert!(
            att.set_db_per_cm(Material::Brick, Band::Ghz5, -1.0)
                .is_err()
        );
        assert!(
            att.set_db_per_cm(Material::Brick, Band::Ghz5, f64::NAN)
                .is_err()
        );
        assert_eq!(att.get_db_per_cm(Material::Brick, Band::Ghz5), 1.0);
        let mut refl = ReflectionTable::default();
        assert!(refl.set_db(Material::Wood, f64::INFINITY).is_err());
        let mut slab = SlabTable::default();
        assert!(slab.set_db(Material::Wood, Band::Ghz2_4, -0.5).is_err());
        // A corrupted table (e.g. from a hand-edited file) is caught by validate().
        let corrupted: AttenuationTable = {
            let mut t = AttenuationTable::default();
            t.entries[0].ghz5 = f64::NAN;
            t
        };
        assert!(corrupted.validate().is_err());
    }

    #[test]
    fn material_indices_are_consistent() {
        for (i, m) in Material::ALL.iter().enumerate() {
            assert_eq!(m.index(), i);
        }
        for (i, b) in Band::ALL.iter().enumerate() {
            assert_eq!(b.index(), i);
        }
    }
}
