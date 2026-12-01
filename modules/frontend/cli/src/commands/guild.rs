//! `join <invite>` and `create <name>...`: becoming a member of a server, or the owner of
//! a new one.

use cord_core::Client;

use crate::error::CliError;

/// Joins the server an invite code or link leads to, and prints its name.
pub async fn join(client: &Client, invite: &str) -> Result<(), CliError> {
    let joined = client.join_guild(invite).await?;
    let name = joined.target_name();
    if joined.new_member == Some(false) {
        println!("already in {name}");
    } else {
        println!("joined {name}");
    }
    Ok(())
}

/// Creates a server owned by the account, and prints its name and id.
pub async fn create(client: &Client, name: &str) -> Result<(), CliError> {
    let guild = client.create_guild(name).await?;
    println!("created {} ({})", guild.name, guild.id);
    Ok(())
}
