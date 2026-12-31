//! File formats, one feature each: manufacturing data ([`gerber`]), KiCad import and export ([`kicad`]),
//! symbols and footprints of EasyEDA ([`easyeda`]), Altium import ([`altium`]), STEP export ([`step`]), DXF and SVG import
//! ([`drawing`]), pictures of pixels traced into curves ([`raster`]), the exchange with mechanical design ([`idx`],
//! [`idf`]).
//! Pure: readers take text or bytes, writers return bytes.

#[cfg(feature = "altium")]
pub mod altium;
#[cfg(any(feature = "dxf", feature = "svg", feature = "idx"))]
pub mod drawing;
#[cfg(feature = "easyeda")]
pub mod easyeda;
#[cfg(feature = "gerber")]
pub mod gerber;
#[cfg(feature = "idf")]
pub mod idf;
#[cfg(feature = "idx")]
pub mod idx;
#[cfg(feature = "kicad")]
pub mod kicad;
#[cfg(feature = "raster")]
pub mod raster;
#[cfg(feature = "step")]
pub mod step;
