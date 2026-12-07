use anyhow::{Context, Ok, Result};
use reqwest::cookie::Jar;
use reqwest::redirect::Policy;
use reqwest::Client;
use std::collections::HashMap;
use std::path::Path;

use crate::ecampus::base_url;
use crate::utils::write_private_file;

/// `cookie_header` is a `Cookie` request header value, e.g. "a=1; b=2".
pub fn session_store(cookie_header: &str, session_file: &Path) -> Result<()> {
    let cookies: HashMap<String, String> = cookie_header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect();

    let text = toml::to_string(&cookies).context("Could not serialize cookies")?;
    write_private_file(session_file, &text).context("Could not write to session file")?;

    Ok(())
}

fn session_load(session_file: &Path) -> Result<HashMap<String, String>> {
    let text = std::fs::read_to_string(session_file).context("Could not open session file")?;

    toml::from_str(&text).context("Could not read session file")
}

pub fn load_session(redirect: Policy, print_cookies: bool, session_file: &Path) -> Result<Client> {
    let url = base_url()?;
    let cookies = session_load(session_file)?;

    let jar = Jar::default();
    if print_cookies {
        println!(
            "Cookies loaded: {}",
            cookies.keys().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    // add_cookie_str parses a single Set-Cookie value, so each cookie is added separately
    for (key, value) in cookies {
        jar.add_cookie_str(&format!("{}={}", key, value), &url);
    }

    let client = Client::builder()
        .redirect(redirect)
        .cookie_store(true)
        .cookie_provider(jar.into())
        .build()
        .context("Could not build client")?;

    Ok(client)
}

pub fn session_available(session_file: &Path) -> bool {
    session_file.is_file()
}
