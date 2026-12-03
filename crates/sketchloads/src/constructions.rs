//! Constructions built from material layers. U-values and surface densities are **computed**
//! from the layers, never copied from a catalogue. No UI code in here.
//!
//! The starter materials carry generic textbook properties, all [CHECK] against the product
//! data of the project.

use crate::loads::Weight;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Layer {
    /// a solid layer: name, thickness (m), conductivity (W/m·K), density (kg/m³)
    Solid { material: String, thickness: f64, k: f64, density: f64 },
    /// an air space or other layer known by its resistance (m²K/W)
    Resistance { name: String, r: f64 },
}
impl Layer {
    pub fn r(&self) -> f64 {
        match self {
            Layer::Solid { thickness, k, .. } => {
                if *k > 0.0 {
                    thickness / k
                } else {
                    0.0
                }
            }
            Layer::Resistance { r, .. } => *r,
        }
    }
    pub fn mass(&self) -> f64 {
        match self {
            Layer::Solid { thickness, density, .. } => thickness * density,
            Layer::Resistance { .. } => 0.0,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Layer::Solid { material, thickness, .. } => format!("{:.0} mm {}", thickness * 1000.0, material),
            Layer::Resistance { name, r } => format!("{name} (R {r:.2})"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Element {
    Wall,
    Roof,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Construction {
    pub name: String,
    pub element: Element,
    /// outside to inside
    pub layers: Vec<Layer>,
}
impl Construction {
    /// Inside and outside surface resistances (m²K/W): the usual design values,
    /// 0.13 / 0.04 for walls and 0.17 / 0.04 for roofs with heat flowing down (cooling).
    pub fn surface_r(&self) -> (f64, f64) {
        match self.element {
            Element::Wall => (0.13, 0.04),
            Element::Roof => (0.17, 0.04),
        }
    }
    pub fn r_total(&self) -> f64 {
        let (rsi, rso) = self.surface_r();
        rsi + rso + self.layers.iter().map(|l| l.r()).sum::<f64>()
    }
    pub fn u_value(&self) -> f64 {
        1.0 / self.r_total()
    }
    /// kg per m² of surface
    pub fn surface_density(&self) -> f64 {
        self.layers.iter().map(|l| l.mass()).sum()
    }
    /// [CHECK] class limits: under 150 kg/m² light, under 400 medium, otherwise heavy.
    pub fn weight(&self) -> Weight {
        let d = self.surface_density();
        if d < 150.0 {
            Weight::Light
        } else if d < 400.0 {
            Weight::Medium
        } else {
            Weight::Heavy
        }
    }
}

fn solid(material: &str, mm: f64, k: f64, density: f64) -> Layer {
    Layer::Solid { material: material.into(), thickness: mm / 1000.0, k, density }
}
fn gap() -> Layer {
    Layer::Resistance { name: "Air space".into(), r: 0.17 }
}

/// Starter materials: (name, conductivity W/m·K, density kg/m³). Generic values, [CHECK].
pub const MATERIALS: [(&str, f64, f64); 10] = [
    ("Clay brick", 0.77, 1700.0),
    ("Dense concrete", 1.4, 2300.0),
    ("Concrete block", 0.51, 1400.0),
    ("Plasterboard", 0.17, 800.0),
    ("Glass wool", 0.04, 12.0),
    ("Rigid foam board", 0.035, 30.0),
    ("Steel sheet", 50.0, 7800.0),
    ("Softwood", 0.13, 500.0),
    ("Fibre cement sheet", 0.25, 1300.0),
    ("Concrete roof tile", 1.5, 2100.0),
];

/// Generic starter constructions, each [CHECK].
pub fn library() -> Vec<Construction> {
    let w = |name: &str, layers: Vec<Layer>| Construction { name: name.into(), element: Element::Wall, layers };
    let r = |name: &str, layers: Vec<Layer>| Construction { name: name.into(), element: Element::Roof, layers };
    vec![
        w("Brick veneer, R2.25 batts", vec![solid("Clay brick", 110.0, 0.77, 1700.0), gap(), solid("Glass wool", 90.0, 0.04, 12.0), solid("Plasterboard", 10.0, 0.17, 800.0)]),
        w("Double brick, cavity", vec![solid("Clay brick", 110.0, 0.77, 1700.0), gap(), solid("Clay brick", 110.0, 0.77, 1700.0), solid("Plasterboard", 10.0, 0.17, 800.0)]),
        w("Concrete tilt panel 150, lined", vec![solid("Dense concrete", 150.0, 1.4, 2300.0), gap(), solid("Glass wool", 50.0, 0.04, 12.0), solid("Plasterboard", 13.0, 0.17, 800.0)]),
        w("Concrete block 190, lined", vec![solid("Concrete block", 190.0, 0.51, 1400.0), gap(), solid("Plasterboard", 13.0, 0.17, 800.0)]),
        w("Metal cladding, framed, R2.25 batts", vec![solid("Steel sheet", 0.5, 50.0, 7800.0), gap(), solid("Glass wool", 90.0, 0.04, 12.0), solid("Plasterboard", 13.0, 0.17, 800.0)]),
        w("Fibre cement, framed, R2.25 batts", vec![solid("Fibre cement sheet", 9.0, 0.25, 1300.0), gap(), solid("Glass wool", 90.0, 0.04, 12.0), solid("Plasterboard", 10.0, 0.17, 800.0)]),
        r("Metal deck roof, R3.3 batts, ceiling", vec![solid("Steel sheet", 0.5, 50.0, 7800.0), gap(), solid("Glass wool", 130.0, 0.04, 12.0), solid("Plasterboard", 13.0, 0.17, 800.0)]),
        r("Tiled roof, R4 batts, ceiling", vec![solid("Concrete roof tile", 20.0, 1.5, 2100.0), gap(), solid("Glass wool", 160.0, 0.04, 12.0), solid("Plasterboard", 13.0, 0.17, 800.0)]),
        r("Concrete slab 200, R2 board over", vec![solid("Rigid foam board", 70.0, 0.035, 30.0), solid("Dense concrete", 200.0, 1.4, 2300.0), solid("Plasterboard", 13.0, 0.17, 800.0)]),
    ]
}

/// A construction by name: the project's own first, then the starter library.
pub fn find(custom: &[Construction], name: &str) -> Option<Construction> {
    if name.is_empty() {
        return None;
    }
    custom.iter().find(|c| c.name == name).cloned().or_else(|| library().into_iter().find(|c| c.name == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brick_veneer_by_hand() {
        // R: 0.04 outside + 0.110/0.77 (0.1429) + air 0.17 + 0.090/0.04 (2.25) + 0.010/0.17 (0.0588) + 0.13 inside
        //  = 2.7917 → U = 0.358 W/m²K
        let c = find(&[], "Brick veneer, R2.25 batts").unwrap();
        assert!((c.r_total() - 2.7917).abs() < 1e-3);
        assert!((c.u_value() - 0.3582).abs() < 1e-3);
        // mass: 0.110 × 1700 + 0.090 × 12 + 0.010 × 800 = 196.1 kg/m² → medium
        assert!((c.surface_density() - 196.08).abs() < 0.01);
        assert_eq!(c.weight(), Weight::Medium);
    }
    #[test]
    fn weights_and_lookup() {
        assert_eq!(find(&[], "Metal cladding, framed, R2.25 batts").unwrap().weight(), Weight::Light);
        assert_eq!(find(&[], "Concrete slab 200, R2 board over").unwrap().weight(), Weight::Heavy);
        assert!(find(&[], "").is_none() && find(&[], "nope").is_none());
        // a project construction with a library name wins
        let mine = Construction { name: "Double brick, cavity".into(), element: Element::Wall, layers: vec![Layer::Resistance { name: "x".into(), r: 0.83 }] };
        assert!((find(&[mine], "Double brick, cavity").unwrap().u_value() - 1.0).abs() < 1e-9);
        // every library item has a sensible U-value
        assert!(library().iter().all(|c| c.u_value() > 0.1 && c.u_value() < 3.0));
    }
}
