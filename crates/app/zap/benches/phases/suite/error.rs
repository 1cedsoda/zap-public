use inception::Inceptioned;

/// Why a benchmark run could not start or finish. Diagnostics of the generated design are not errors: they
/// are collected in the report, and the smoke test asserts that there are none.
#[inception::error]
pub enum BenchError {
    #[code("bench.args")]
    #[description("The command line could not be understood; `--help` lists the options.")]
    Args { arg: String },
    #[code("bench.path")]
    #[description("A generated file name is not a valid virtual path.")]
    Path { path: String },
    #[code("bench.world")]
    #[description("The generated project could not be put into a world.")]
    World {
        #[caused_by(inception)]
        source: zap_base::world::WorldError,
    },
    #[code("bench.sketch")]
    #[description("An entity of the synthetic sketch was refused.")]
    Sketch { name: String },
    #[code("bench.poly")]
    #[description("A synthetic track could not be stroked.")]
    Poly {
        #[caused_by(inception)]
        source: zap_geom::poly::PolyError,
    },
    #[code("bench.io")]
    #[description("Writing the report failed.")]
    Io {
        #[caused_by(inception)]
        source: Inceptioned<std::io::Error>,
    },
}
