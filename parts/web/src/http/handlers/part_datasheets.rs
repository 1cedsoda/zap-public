use laravel::http::UploadedFile;
use laravel::inertia;
use laravel::prelude::*;
use laravel::task;
use laravel::validation::invalid;
use zs_engine::Uploaded;
use zs_model::Id;

use crate::models::User;
use crate::services::part_world::{ask, tenant};

#[laravel::input]
#[validate(authenticated)]
pub struct UploadDatasheet {
    #[validate(required, mimes("pdf"), max_kilobytes(15360))]
    datasheet: UploadedFile,
}

/// Reads a user's own datasheet and draws what it gives, for that user alone.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
    Valid(form): Valid<UploadDatasheet>,
) -> laravel::Result<Redirect> {
    let asked = Id(id);
    let (id, question) = ask(move |engine| {
        engine
            .part(&asked)
            .map(|part| (part.id.clone(), engine.upload_question(&part.id)))
    })
    .await?
    .or_abort(404)?;
    let pdf = form.datasheet.bytes().await?.to_vec();

    // Reading takes seconds, so it happens without the engine: everybody else would wait.
    let (pdf, reading) = task::spawn_blocking(move || {
        let reading = question.read(&pdf);
        (pdf, reading)
    })
    .await?;
    let owner = tenant(&user);
    match ask(move |engine| engine.add_document(&id, &pdf, &reading, &owner)).await? {
        Ok(uploaded) => inertia::flash("toast", found(&uploaded))?,
        Err(error) => invalid!(datasheet => error),
    }

    Ok(Redirect::back())
}

fn found(uploaded: &Uploaded) -> String {
    let made = match (uploaded.symbol, uploaded.footprint) {
        (true, true) => "a symbol and a footprint were made from it",
        (true, false) => "a symbol was made from it",
        (false, true) => "a footprint was made from it",
        (false, false) => "nothing could be made from it",
    };
    let pins = match uploaded.pins {
        0 => "No pin table was found".to_owned(),
        1 => "One pin was read".to_owned(),
        n => format!("{n} pins were read"),
    };
    let notes = uploaded.notes.join("; ");
    let notes = if notes.is_empty() { notes } else { format!(" ({notes})") };

    format!("Your datasheet is saved for you alone. {pins}, and {made}{notes}.")
}
