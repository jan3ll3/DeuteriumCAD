//! Materials: physical properties for mass and simulation, and the
//! appearance a body is drawn with. A body has a physical material (Steel
//! when none is assigned) and optionally an appearance that
//! overrides the material's own. The built-in library is [`library`];
//! a document can add its own materials.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// How a surface looks: a metallic/roughness description, as used by
/// real-time physically based renderers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    /// Base colour, linear-ish sRGB components in 0..1.
    pub color: [f32; 3],
    /// 0 for dielectrics (plastics, paint, wood), 1 for bare metals.
    pub metallic: f32,
    /// Microfacet roughness, 0.02 (mirror) to 1 (chalk).
    pub roughness: f32,
    /// 1 opaque, less for glass and clear plastics.
    pub opacity: f32,
}

/// A material: physical properties in SI-friendly engineering units and
/// its default appearance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    /// Identifier (`steel`, `aluminum_6061`, …).
    pub key: String,
    /// Display name.
    pub name: String,
    /// Library category (Metal, Plastic, Wood, Other).
    pub category: String,
    /// Density, g/cm³.
    pub density: f64,
    /// Young's modulus, MPa.
    pub youngs_modulus: f64,
    /// Poisson's ratio.
    pub poisson: f64,
    /// Yield strength, MPa.
    pub yield_strength: f64,
    /// Ultimate tensile strength, MPa.
    pub tensile_strength: f64,
    /// Thermal conductivity, W/(m·K).
    pub conductivity: f64,
    /// Specific heat, J/(kg·K).
    pub specific_heat: f64,
    /// Linear thermal expansion, 1/K.
    pub expansion: f64,
    /// Default appearance.
    pub appearance: Appearance,
}

impl Material {
    /// Mass in grams of a volume in mm³.
    pub fn mass_g(&self, volume_mm3: f64) -> f64 {
        // g/cm³ × mm³ / 1000.
        self.density * volume_mm3 / 1000.0
    }
}

/// The material a body has when none is assigned.
pub const DEFAULT_MATERIAL: &str = "steel";

#[allow(clippy::too_many_arguments)]
fn m(
    key: &str,
    name: &str,
    category: &str,
    density: f64,
    youngs_gpa: f64,
    poisson: f64,
    yield_strength: f64,
    tensile_strength: f64,
    conductivity: f64,
    specific_heat: f64,
    expansion_um: f64,
    look: ([f32; 3], f32, f32, f32),
) -> Material {
    Material {
        key: key.into(),
        name: name.into(),
        category: category.into(),
        density,
        youngs_modulus: youngs_gpa * 1000.0,
        poisson,
        yield_strength,
        tensile_strength,
        conductivity,
        specific_heat,
        expansion: expansion_um * 1e-6,
        appearance: Appearance {
            color: look.0,
            metallic: look.1,
            roughness: look.2,
            opacity: look.3,
        },
    }
}

/// The built-in materials (typical handbook values).
pub fn library() -> &'static [Material] {
    static LIB: OnceLock<Vec<Material>> = OnceLock::new();
    LIB.get_or_init(|| {
        let metal = "Metal";
        let plastic = "Plastic";
        let wood = "Wood";
        let other = "Other";
        vec![
            m(
                "steel",
                "Steel",
                metal,
                7.85,
                210.0,
                0.30,
                250.0,
                400.0,
                50.0,
                470.0,
                12.0,
                ([0.62, 0.63, 0.65], 1.0, 0.35, 1.0),
            ),
            m(
                "steel_1045",
                "Steel AISI 1045",
                metal,
                7.87,
                206.0,
                0.29,
                530.0,
                625.0,
                49.8,
                486.0,
                11.2,
                ([0.60, 0.61, 0.63], 1.0, 0.3, 1.0),
            ),
            m(
                "stainless_304",
                "Stainless Steel 304",
                metal,
                8.0,
                193.0,
                0.29,
                215.0,
                505.0,
                16.2,
                500.0,
                17.3,
                ([0.72, 0.72, 0.74], 1.0, 0.22, 1.0),
            ),
            m(
                "stainless_316",
                "Stainless Steel 316",
                metal,
                8.0,
                193.0,
                0.30,
                205.0,
                515.0,
                16.3,
                500.0,
                16.0,
                ([0.71, 0.71, 0.73], 1.0, 0.24, 1.0),
            ),
            m(
                "cast_iron",
                "Cast Iron (Gray)",
                metal,
                7.2,
                110.0,
                0.26,
                130.0,
                200.0,
                46.0,
                490.0,
                10.8,
                ([0.35, 0.35, 0.36], 1.0, 0.6, 1.0),
            ),
            m(
                "aluminum_6061",
                "Aluminum 6061-T6",
                metal,
                2.70,
                68.9,
                0.33,
                276.0,
                310.0,
                167.0,
                896.0,
                23.6,
                ([0.80, 0.81, 0.83], 1.0, 0.3, 1.0),
            ),
            m(
                "aluminum_7075",
                "Aluminum 7075-T6",
                metal,
                2.81,
                71.7,
                0.33,
                503.0,
                572.0,
                130.0,
                960.0,
                23.4,
                ([0.78, 0.79, 0.81], 1.0, 0.28, 1.0),
            ),
            m(
                "titanium",
                "Titanium Ti-6Al-4V",
                metal,
                4.43,
                113.8,
                0.34,
                880.0,
                950.0,
                6.7,
                526.0,
                8.6,
                ([0.58, 0.56, 0.53], 1.0, 0.35, 1.0),
            ),
            m(
                "copper",
                "Copper",
                metal,
                8.96,
                117.0,
                0.34,
                70.0,
                220.0,
                401.0,
                385.0,
                16.5,
                ([0.95, 0.64, 0.54], 1.0, 0.25, 1.0),
            ),
            m(
                "brass",
                "Brass C360",
                metal,
                8.5,
                97.0,
                0.31,
                310.0,
                385.0,
                115.0,
                380.0,
                20.5,
                ([0.89, 0.74, 0.40], 1.0, 0.25, 1.0),
            ),
            m(
                "bronze",
                "Bronze C932",
                metal,
                8.93,
                100.0,
                0.34,
                125.0,
                240.0,
                58.0,
                376.0,
                18.0,
                ([0.80, 0.55, 0.32], 1.0, 0.35, 1.0),
            ),
            m(
                "magnesium",
                "Magnesium AZ31B",
                metal,
                1.77,
                45.0,
                0.35,
                200.0,
                260.0,
                96.0,
                1000.0,
                26.0,
                ([0.74, 0.75, 0.76], 1.0, 0.4, 1.0),
            ),
            m(
                "gold",
                "Gold",
                metal,
                19.3,
                79.0,
                0.42,
                205.0,
                220.0,
                318.0,
                129.0,
                14.2,
                ([1.0, 0.77, 0.34], 1.0, 0.2, 1.0),
            ),
            m(
                "abs",
                "ABS Plastic",
                plastic,
                1.04,
                2.3,
                0.35,
                40.0,
                44.0,
                0.17,
                1400.0,
                90.0,
                ([0.85, 0.85, 0.83], 0.0, 0.5, 1.0),
            ),
            m(
                "pla",
                "PLA",
                plastic,
                1.24,
                3.5,
                0.36,
                60.0,
                65.0,
                0.13,
                1800.0,
                68.0,
                ([0.93, 0.93, 0.92], 0.0, 0.45, 1.0),
            ),
            m(
                "petg",
                "PETG",
                plastic,
                1.27,
                2.1,
                0.40,
                50.0,
                53.0,
                0.20,
                1200.0,
                60.0,
                ([0.80, 0.86, 0.90], 0.0, 0.25, 0.85),
            ),
            m(
                "nylon_6",
                "Nylon 6",
                plastic,
                1.14,
                2.7,
                0.39,
                70.0,
                80.0,
                0.25,
                1700.0,
                85.0,
                ([0.94, 0.93, 0.88], 0.0, 0.55, 1.0),
            ),
            m(
                "polycarbonate",
                "Polycarbonate",
                plastic,
                1.20,
                2.4,
                0.37,
                62.0,
                66.0,
                0.20,
                1200.0,
                68.0,
                ([0.90, 0.92, 0.95], 0.0, 0.1, 0.5),
            ),
            m(
                "acrylic",
                "Acrylic (PMMA)",
                plastic,
                1.18,
                3.2,
                0.37,
                70.0,
                72.0,
                0.19,
                1470.0,
                70.0,
                ([0.92, 0.95, 0.97], 0.0, 0.05, 0.35),
            ),
            m(
                "acetal",
                "Acetal (POM)",
                plastic,
                1.41,
                2.9,
                0.35,
                65.0,
                70.0,
                0.31,
                1460.0,
                110.0,
                ([0.97, 0.97, 0.96], 0.0, 0.35, 1.0),
            ),
            m(
                "hdpe",
                "HDPE",
                plastic,
                0.95,
                1.0,
                0.42,
                26.0,
                32.0,
                0.48,
                1900.0,
                120.0,
                ([0.95, 0.95, 0.93], 0.0, 0.6, 1.0),
            ),
            m(
                "rubber",
                "Rubber (Natural)",
                other,
                0.92,
                0.05,
                0.49,
                15.0,
                25.0,
                0.13,
                2000.0,
                200.0,
                ([0.08, 0.08, 0.08], 0.0, 0.9, 1.0),
            ),
            m(
                "oak",
                "Oak",
                wood,
                0.75,
                12.0,
                0.35,
                50.0,
                90.0,
                0.17,
                2000.0,
                5.0,
                ([0.69, 0.50, 0.30], 0.0, 0.7, 1.0),
            ),
            m(
                "pine",
                "Pine",
                wood,
                0.50,
                9.0,
                0.35,
                35.0,
                80.0,
                0.12,
                2300.0,
                5.0,
                ([0.86, 0.71, 0.48], 0.0, 0.75, 1.0),
            ),
            m(
                "glass",
                "Glass",
                other,
                2.5,
                70.0,
                0.22,
                33.0,
                33.0,
                1.0,
                840.0,
                9.0,
                ([0.85, 0.92, 0.95], 0.0, 0.03, 0.25),
            ),
            m(
                "concrete",
                "Concrete",
                other,
                2.4,
                30.0,
                0.20,
                3.0,
                3.0,
                1.7,
                880.0,
                12.0,
                ([0.66, 0.65, 0.62], 0.0, 0.95, 1.0),
            ),
            m(
                "carbon_fiber",
                "Carbon Fiber Composite",
                other,
                1.6,
                70.0,
                0.10,
                600.0,
                600.0,
                5.0,
                1100.0,
                2.0,
                ([0.12, 0.12, 0.13], 0.0, 0.25, 1.0),
            ),
        ]
    })
}

/// Appearances that are not tied to a physical material (paints and
/// finishes), named after common paints and finishes.
pub fn paints() -> &'static [(&'static str, &'static str, Appearance)] {
    PAINTS
}

const fn a(c: [f32; 3], metallic: f32, roughness: f32) -> Appearance {
    Appearance {
        color: c,
        metallic,
        roughness,
        opacity: 1.0,
    }
}

static PAINTS: &[(&str, &str, Appearance)] = &[
    (
        "paint_red",
        "Paint - Enamel Glossy (Red)",
        a([0.75, 0.08, 0.07], 0.0, 0.15),
    ),
    (
        "paint_blue",
        "Paint - Enamel Glossy (Blue)",
        a([0.08, 0.22, 0.65], 0.0, 0.15),
    ),
    (
        "paint_yellow",
        "Paint - Enamel Glossy (Yellow)",
        a([0.95, 0.75, 0.08], 0.0, 0.15),
    ),
    (
        "paint_green",
        "Paint - Enamel Glossy (Green)",
        a([0.10, 0.50, 0.18], 0.0, 0.15),
    ),
    (
        "paint_black",
        "Paint - Enamel Glossy (Black)",
        a([0.03, 0.03, 0.03], 0.0, 0.12),
    ),
    (
        "paint_white",
        "Paint - Enamel Glossy (White)",
        a([0.92, 0.92, 0.90], 0.0, 0.15),
    ),
    (
        "powder_black",
        "Powder Coat (Black)",
        a([0.05, 0.05, 0.05], 0.0, 0.6),
    ),
    (
        "anodized_black",
        "Aluminum - Anodized (Black)",
        a([0.06, 0.06, 0.07], 1.0, 0.4),
    ),
    (
        "anodized_red",
        "Aluminum - Anodized (Red)",
        a([0.55, 0.06, 0.08], 1.0, 0.35),
    ),
    (
        "anodized_blue",
        "Aluminum - Anodized (Blue)",
        a([0.10, 0.25, 0.65], 1.0, 0.35),
    ),
    (
        "chrome",
        "Chrome - Polished",
        a([0.85, 0.86, 0.88], 1.0, 0.04),
    ),
    (
        "plastic_matte_gray",
        "Plastic - Matte (Gray)",
        a([0.45, 0.46, 0.48], 0.0, 0.8),
    ),
];

/// A built-in material by key or (case-insensitive) name.
pub fn find(key: &str) -> Option<&'static Material> {
    let k = key.trim();
    library()
        .iter()
        .find(|m| m.key == k || m.name.eq_ignore_ascii_case(k))
}

/// A built-in appearance by key or name: a paint, or a material's own.
pub fn find_appearance(key: &str) -> Option<Appearance> {
    let k = key.trim();
    paints()
        .iter()
        .find(|(id, name, _)| *id == k || name.eq_ignore_ascii_case(k))
        .map(|(_, _, a)| *a)
        .or_else(|| find(k).map(|m| m.appearance))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_is_consistent() {
        let mut keys = std::collections::HashSet::new();
        for m in library() {
            assert!(keys.insert(m.key.clone()), "duplicate {}", m.key);
            assert!(m.density > 0.0 && m.youngs_modulus > 0.0);
            assert!((0.0..0.5).contains(&m.poisson));
            assert!(m.tensile_strength >= m.yield_strength);
            let a = m.appearance;
            assert!((0.0..=1.0).contains(&a.metallic) && a.roughness > 0.0);
        }
        for (k, _, _) in paints() {
            assert!(keys.insert(k.to_string()), "duplicate {k}");
        }
        assert!(find(DEFAULT_MATERIAL).is_some());
        assert_eq!(find("aluminum 6061-t6").unwrap().key, "aluminum_6061");
        assert!(find_appearance("Chrome - Polished").is_some());
        // 1000 mm³ of steel weighs 7.85 g.
        assert!((find("steel").unwrap().mass_g(1000.0) - 7.85).abs() < 1e-12);
    }
}
