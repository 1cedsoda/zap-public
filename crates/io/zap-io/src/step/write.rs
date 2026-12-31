//! The ISO 10303-21 text of an [`Assembly`]: one product per part body and one for the board, placed by
//! `NEXT_ASSEMBLY_USAGE_OCCURRENCE` under a root product, exact B-rep solids
//! (`ADVANCED_BREP_SHAPE_REPRESENTATION`), colours as presentation styles, lengths in millimeters.
//!
//! The text is a function of the assembly alone: entities are numbered in the order they are written,
//! numbers are printed from integers (nanometers as exact decimal millimeters), and the header's time
//! stamp is a fixed value unless the caller passes one.

use std::collections::BTreeMap;

use crate::step::brep::{Brep, Curve, P3, Surface};

/// The application protocol the file declares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Schema {
    /// AP214 (`AUTOMOTIVE_DESIGN`): read by every MCAD tool.
    #[default]
    Ap214,
    /// AP242 (`AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`), edition 1; the same entities.
    Ap242,
}

/// How the file is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub schema: Schema,
    /// The header's time stamp (ISO 8601); a fixed date by default, so the same board gives the same file.
    pub timestamp: String,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            schema: Schema::Ap214,
            timestamp: "1970-01-01T00:00:00".to_owned(),
        }
    }
}

/// An sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// One solid or surface of a product, with its name and colour.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Body {
    pub name: String,
    pub solid: Brep,
    pub color: Color,
    /// The faces bound no volume: they are written as a surface.
    pub open: bool,
    /// Faces of another colour, by index.
    pub painted: BTreeMap<usize, Color>,
}

impl Body {
    /// A solid in one colour.
    pub fn solid(name: String, solid: Brep, color: Color) -> Body {
        Body {
            name,
            solid,
            color,
            open: false,
            painted: BTreeMap::new(),
        }
    }
}

/// A part (or the board) as a product: its solids in its own frame, and what it is put together from.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Product {
    pub name: String,
    pub bodies: Vec<Body>,
    /// Of products before this one in the [`Assembly`].
    pub parts: Vec<Occurrence>,
}

/// A right-handed frame: `origin`, the `z` axis and the `x` axis (perpendicular to `z`), in the parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pose {
    pub origin: P3,
    pub z: P3,
    pub x: P3,
}

impl Pose {
    pub const IDENTITY: Pose = Pose {
        origin: [0, 0, 0],
        z: [0, 0, 1],
        x: [1, 0, 0],
    };
}

/// One placed product in an assembly: the instance name (a reference designator) and its pose.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Occurrence {
    pub name: String,
    pub product: usize,
    pub pose: Pose,
}

/// The root product `name` with its occurrences of `products`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Assembly {
    pub name: String,
    pub products: Vec<Product>,
    pub occurrences: Vec<Occurrence>,
}

/// A length in nanometers as millimeters: an exact decimal with a point (`1.6`, `0.`, `-12.000125`).
pub(crate) fn mm(nm: i64) -> String {
    let sign = if nm < 0 { "-" } else { "" };
    let abs = nm.unsigned_abs();
    let (whole, frac) = (abs / 1_000_000, abs % 1_000_000);
    if frac == 0 {
        return format!("{sign}{whole}.");
    }
    let digits = format!("{frac:06}");
    format!("{sign}{whole}.{}", digits.trim_end_matches('0'))
}

/// A colour channel as a fraction with six decimals, rounded half up.
fn channel(v: u8) -> String {
    let millionths = (u32::from(v) * 1_000_000 + 127) / 255;
    format!("{}.{:06}", millionths / 1_000_000, millionths % 1_000_000)
}

/// A STEP string literal: `'` doubled, `\` doubled, everything outside printable ASCII as `\X2\` (UTF-16
/// code units in hex).
pub(crate) fn string(s: &str) -> String {
    let mut out = String::from("'");
    let mut wide = String::new();
    let flush = |out: &mut String, wide: &mut String| {
        if !wide.is_empty() {
            out.push_str("\\X2\\");
            out.push_str(wide);
            out.push_str("\\X0\\");
            wide.clear();
        }
    };
    for c in s.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut out, &mut wide);
            match c {
                '\'' => out.push_str("''"),
                '\\' => out.push_str("\\\\"),
                c => out.push(c),
            }
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                wide.push_str(&format!("{u:04X}"));
            }
        }
    }
    flush(&mut out, &mut wide);
    out.push('\'');
    out
}

fn list(ids: &[usize]) -> String {
    let items: Vec<String> = ids.iter().map(|i| format!("#{i}")).collect();
    format!("({})", items.join(","))
}

fn flag(b: bool) -> &'static str {
    if b { ".T." } else { ".F." }
}

struct Writer {
    lines: Vec<String>,
    points: BTreeMap<P3, usize>,
    directions: BTreeMap<P3, usize>,
}

impl Writer {
    fn add(&mut self, entity: String) -> usize {
        self.lines.push(entity);
        self.lines.len()
    }

    fn point(&mut self, p: P3) -> usize {
        if let Some(&id) = self.points.get(&p) {
            return id;
        }
        let id = self.add(format!(
            "CARTESIAN_POINT('',({},{},{}))",
            mm(p[0]),
            mm(p[1]),
            mm(p[2])
        ));
        self.points.insert(p, id);
        id
    }

    /// A direction from integer ratios; readers normalize it.
    fn direction(&mut self, d: P3) -> usize {
        let d = crate::step::brep::reduce(d.map(i128::from)).unwrap_or([0, 0, 1]);
        if let Some(&id) = self.directions.get(&d) {
            return id;
        }
        let id = self.add(format!("DIRECTION('',({}.,{}.,{}.))", d[0], d[1], d[2]));
        self.directions.insert(d, id);
        id
    }

    fn placement(&mut self, origin: P3, z: P3, x: P3) -> usize {
        let (o, z, x) = (self.point(origin), self.direction(z), self.direction(x));
        self.add(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"))
    }

    fn poses(&mut self, occurrences: &[Occurrence]) -> Vec<usize> {
        let of = occurrences.iter().map(|o| o.pose);
        of.map(|p| self.placement(p.origin, p.z, p.x)).collect()
    }

    /// The entity of the body, and those of its faces.
    fn brep(&mut self, body: &Body) -> (usize, Vec<usize>) {
        let brep = &body.solid;
        let vertices: Vec<usize> = brep
            .vertices
            .iter()
            .map(|p| {
                let pt = self.point(*p);
                self.add(format!("VERTEX_POINT('',#{pt})"))
            })
            .collect();
        let edges: Vec<usize> = brep
            .edges
            .iter()
            .map(|e| {
                let curve = match &e.curve {
                    Curve::Line => {
                        let (a, b) = (brep.vertices[e.start], brep.vertices[e.end]);
                        let dir = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                        let (p, d) = (self.point(a), self.direction(dir));
                        let v = self.add(format!("VECTOR('',#{d},1.)"));
                        self.add(format!("LINE('',#{p},#{v})"))
                    }
                    Curve::Circle {
                        center,
                        axis,
                        x,
                        radius,
                    } => {
                        let a = self.placement(*center, *axis, *x);
                        self.add(format!("CIRCLE('',#{a},{})", mm(*radius)))
                    }
                };
                self.add(format!(
                    "EDGE_CURVE('',#{},#{},#{curve},.T.)",
                    vertices[e.start], vertices[e.end]
                ))
            })
            .collect();
        let mut faces = Vec::new();
        for face in &brep.faces {
            let surface = match &face.surface {
                Surface::Plane { origin, normal, x } => {
                    let a = self.placement(*origin, *normal, *x);
                    self.add(format!("PLANE('',#{a})"))
                }
                Surface::Cylinder {
                    origin,
                    axis,
                    x,
                    radius,
                } => {
                    let a = self.placement(*origin, *axis, *x);
                    self.add(format!("CYLINDRICAL_SURFACE('',#{a},{})", mm(*radius)))
                }
            };
            let mut bounds = Vec::new();
            for bound in &face.bounds {
                let oriented: Vec<usize> = bound
                    .edges
                    .iter()
                    .map(|(e, forward)| {
                        self.add(format!("ORIENTED_EDGE('',*,*,#{},{})", edges[*e], flag(*forward)))
                    })
                    .collect();
                let lp = self.add(format!("EDGE_LOOP('',{})", list(&oriented)));
                let kind = if bound.outer {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                bounds.push(self.add(format!("{kind}('',#{lp},.T.)")));
            }
            faces.push(self.add(format!(
                "ADVANCED_FACE('',{},#{surface},{})",
                list(&bounds),
                flag(face.same_sense)
            )));
        }
        let name = string(&body.name);
        let whole = if body.open {
            let shell = self.add(format!("OPEN_SHELL('',{})", list(&faces)));
            self.add(format!("SHELL_BASED_SURFACE_MODEL({name},(#{shell}))"))
        } else {
            let shell = self.add(format!("CLOSED_SHELL('',{})", list(&faces)));
            self.add(format!("MANIFOLD_SOLID_BREP({name},#{shell})"))
        };
        (whole, faces)
    }
}

struct Context {
    product: usize,
    definition: usize,
    geometry: usize,
}

struct Written {
    definition: usize,
    representation: usize,
}

impl Writer {
    fn context(&mut self, schema: Schema) -> Context {
        let (name, protocol, year) = match schema {
            Schema::Ap214 => ("automotive_design", "automotive_design", 2000),
            Schema::Ap242 => (
                "managed model based 3d engineering",
                "ap242_managed_model_based_3d_engineering",
                2014,
            ),
        };
        let app = self.add(format!("APPLICATION_CONTEXT('{name}')"));
        self.add(format!(
            "APPLICATION_PROTOCOL_DEFINITION('international standard','{protocol}',{year},#{app})"
        ));
        let product = self.add(format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
        let definition = self.add(format!(
            "PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"
        ));
        let length = self.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".to_owned());
        let angle = self.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".to_owned());
        let solid = self.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".to_owned());
        let uncertainty = self.add(format!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-06),#{length},'distance_accuracy_value','confusion accuracy')"
        ));
        let geometry = self.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{uncertainty}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle},#{solid}))REPRESENTATION_CONTEXT('Context3D','3D Context with 1 nm uncertainty'))"
        ));
        Context {
            product,
            definition,
            geometry,
        }
    }

    /// The product, its definition and shape; `items` go into its shape representation after the origin.
    fn product(
        &mut self,
        ctx: &Context,
        name: &str,
        representation: &str,
        items: &[usize],
        origin: usize,
    ) -> (Written, usize) {
        let p = self.add(format!(
            "PRODUCT({},{},'',(#{}))",
            string(name),
            string(name),
            ctx.product
        ));
        let formation = self.add(format!("PRODUCT_DEFINITION_FORMATION('','',#{p})"));
        let definition = self.add(format!(
            "PRODUCT_DEFINITION('design','',#{formation},#{})",
            ctx.definition
        ));
        let shape = self.add(format!("PRODUCT_DEFINITION_SHAPE('','',#{definition})"));
        let mut all = vec![origin];
        all.extend_from_slice(items);
        let rep = self.add(format!(
            "{representation}({},{},#{})",
            string(name),
            list(&all),
            ctx.geometry
        ));
        self.add(format!("SHAPE_DEFINITION_REPRESENTATION(#{shape},#{rep})"));
        (
            Written {
                definition,
                representation: rep,
            },
            p,
        )
    }

    /// The presentation style of a colour, written once per colour.
    fn style(&mut self, color: Color, styles: &mut BTreeMap<Color, usize>) -> usize {
        if let Some(&id) = styles.get(&color) {
            return id;
        }
        let rgb = self.add(format!(
            "COLOUR_RGB('',{},{},{})",
            channel(color.r),
            channel(color.g),
            channel(color.b)
        ));
        let fill = self.add(format!("FILL_AREA_STYLE_COLOUR('',#{rgb})"));
        let area = self.add(format!("FILL_AREA_STYLE('',(#{fill}))"));
        let surface = self.add(format!("SURFACE_STYLE_FILL_AREA(#{area})"));
        let side = self.add(format!("SURFACE_SIDE_STYLE('',(#{surface}))"));
        let usage = self.add(format!("SURFACE_STYLE_USAGE(.BOTH.,#{side})"));
        let id = self.add(format!("PRESENTATION_STYLE_ASSIGNMENT((#{usage}))"));
        styles.insert(color, id);
        id
    }

    /// Puts the occurrences of an assembly, whose placements are in its shape representation already, into it.
    fn occurrences(
        &mut self,
        (whole, origin): (&Written, usize),
        occurrences: &[Occurrence],
        poses: &[usize],
        products: &[Written],
        count: &mut usize,
    ) {
        for (occurrence, pose) in occurrences.iter().zip(poses) {
            *count += 1;
            let Some(child) = products.get(occurrence.product) else {
                continue;
            };
            let usage = self.add(format!(
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE('{count}',{},'',#{},#{},$)",
                string(&occurrence.name),
                whole.definition,
                child.definition
            ));
            let shape = self.add(format!("PRODUCT_DEFINITION_SHAPE('','',#{usage})"));
            let transform = self.add(format!("ITEM_DEFINED_TRANSFORMATION('','',#{origin},#{pose})"));
            let relation = self.add(format!(
                "(REPRESENTATION_RELATIONSHIP('','',#{},#{})REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{transform})SHAPE_REPRESENTATION_RELATIONSHIP())",
                child.representation, whole.representation
            ));
            self.add(format!(
                "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{relation},#{shape})"
            ));
        }
    }
}

/// The STEP file of `assembly`.
pub fn write(assembly: &Assembly, options: &Options) -> String {
    let mut w = Writer {
        lines: Vec::new(),
        points: BTreeMap::new(),
        directions: BTreeMap::new(),
    };
    let ctx = w.context(options.schema);
    let mut styles = BTreeMap::new();
    let mut styled = Vec::new();
    let mut products = Vec::new();
    let mut product_ids = Vec::new();
    let mut count = 0;
    for product in &assembly.products {
        let mut solids = Vec::new();
        for body in &product.bodies {
            let (solid, faces) = w.brep(body);
            let style = w.style(body.color, &mut styles);
            styled.push(w.add(format!("STYLED_ITEM('color',(#{style}),#{solid})")));
            for (face, color) in &body.painted {
                let Some(face) = faces.get(*face) else { continue };
                let style = w.style(*color, &mut styles);
                styled.push(w.add(format!("STYLED_ITEM('color',(#{style}),#{face})")));
            }
            solids.push(solid);
        }
        let origin = w.placement([0, 0, 0], [0, 0, 1], [1, 0, 0]);
        let poses = w.poses(&product.parts);
        let solid = product.bodies.iter().all(|b| !b.open) && poses.is_empty();
        solids.extend_from_slice(&poses);
        let (written, p) = w.product(
            &ctx,
            &product.name,
            if solid {
                "ADVANCED_BREP_SHAPE_REPRESENTATION"
            } else {
                "SHAPE_REPRESENTATION"
            },
            &solids,
            origin,
        );
        w.occurrences((&written, origin), &product.parts, &poses, &products, &mut count);
        products.push(written);
        product_ids.push(p);
    }
    let origin = w.placement([0, 0, 0], [0, 0, 1], [1, 0, 0]);
    let poses = w.poses(&assembly.occurrences);
    let (root, root_id) = w.product(&ctx, &assembly.name, "SHAPE_REPRESENTATION", &poses, origin);
    product_ids.push(root_id);
    w.add(format!(
        "PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,{})",
        list(&product_ids)
    ));
    w.occurrences(
        (&root, origin),
        &assembly.occurrences,
        &poses,
        &products,
        &mut count,
    );
    if !styled.is_empty() {
        w.add(format!(
            "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',{},#{})",
            list(&styled),
            ctx.geometry
        ));
    }

    let schema = match options.schema {
        Schema::Ap214 => "AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }",
        Schema::Ap242 => "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }",
    };
    let mut out = String::new();
    out.push_str("ISO-10303-21;\nHEADER;\n");
    out.push_str("FILE_DESCRIPTION(('ZapDesigner board assembly'),'2;1');\n");
    out.push_str(&format!(
        "FILE_NAME({},{},(''),(''),'ZapDesigner','ZapDesigner','');\n",
        string(&format!("{}.step", assembly.name)),
        string(&options.timestamp)
    ));
    out.push_str(&format!("FILE_SCHEMA(('{schema}'));\nENDSEC;\nDATA;\n"));
    for (i, line) in w.lines.iter().enumerate() {
        out.push_str(&format!("#{}={line};\n", i + 1));
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out
}
