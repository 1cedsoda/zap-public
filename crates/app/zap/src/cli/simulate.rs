//! `zap simulate`: the simulation contract on standard input and output (docs 11, "Out-of-process engines").

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use zap_solvers::sim::{Request, SimError};

use crate::cli::Env;
use crate::cli::args::SimulateArgs;
use crate::cli::error::CliError;
use crate::cli::report::write_all;
use crate::sim::{Settings, Simulation};

pub fn simulate(
    args: &SimulateArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let text = if args.request == Path::new("-") {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| CliError::at(&args.request, e))?;
        text
    } else {
        let path = env.resolve(Some(&args.request));
        std::fs::read_to_string(&path).map_err(|e| CliError::at(&path, e))?
    };
    let mut settings = Settings::from_process();
    if let Some(program) = &args.ngspice {
        settings.engine = program.clone();
    }
    settings.cache = args.cache.as_deref().map(|dir| env.resolve(Some(dir)));
    settings.timeout = Duration::from_secs(args.timeout);

    let result = serde_json::from_str(&text)
        .map_err(|e| SimError::invalid(e.to_string()))
        .and_then(Request::from_json)
        .and_then(|request| Simulation::new(&settings).run(&request));
    let response = match result {
        Ok(response) => response,
        Err(e) => {
            write_all(err, &format!("zap: {}: {e} {}\n", e.code(), e.detail()))?;
            return Ok(2);
        }
    };
    let json = serde_json::to_string(&response).map_err(|e| CliError::json(e))?;
    write_all(out, &format!("{json}\n"))?;
    Ok(0)
}
