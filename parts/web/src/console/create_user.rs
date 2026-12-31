use laravel::console::{Console, command};
use laravel::model::create;

use crate::models::User;

/// Create a user who can sign in. There is no public registration.
#[command("user:create")]
async fn create_user(
    /// The email address to sign in with.
    email: String,
    /// The name shown in the navigation.
    #[arg(long)]
    name: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    let password = laravel::str::random(20);
    let email = email.to_lowercase();
    let name = name.unwrap_or_else(|| email.clone());
    create!(User {
        name: &name,
        email: &email,
        password: password.as_str()
    })
    .await?;

    console.success(format!("Created {email}."));
    console.line(format!("Password: {password}"));

    Ok(())
}
