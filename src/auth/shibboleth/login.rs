use anyhow::{Context, Result};
use reqwest::cookie::{CookieStore, Jar};
use reqwest::redirect::Policy;
use reqwest::{Client, Url};
use std::path::Path;
use std::sync::Arc;

use crate::auth::shibboleth::credentials::Credentials;
use crate::auth::shibboleth::session_store::{load_session, session_available, session_store};
use crate::ecampus::base_url;
use crate::utils::selector;

use indicatif::{ProgressBar, ProgressStyle};

async fn verify(client: &Client) -> Result<()> {
    let r = client
        .get(base_url()?.join("ilias.php?baseClass=ildashboardgui")?)
        .send()
        .await
        .context("Failed to send verification request")?;

    if r.status().is_redirection() {
        let location = r
            .headers()
            .get("Location")
            .and_then(|l| l.to_str().ok())
            .unwrap_or_default();

        if location.contains("login.php") {
            anyhow::bail!("Session invalid");
        }
    }

    Ok(())
}

/// The first form of a page, with every field it would submit by default.
struct Form {
    action: Url,
    fields: Vec<(String, String)>,
}

impl Form {
    fn parse(page_url: &Url, html: &str) -> Result<Form> {
        let document = scraper::Html::parse_document(html);
        let form_selector = selector("form")?;
        let field_selector = selector("input[name], button[name]")?;

        let form = document
            .select(&form_selector)
            .next()
            .context("Page contains no form")?;

        let action = match form.value().attr("action") {
            Some(action) if !action.is_empty() => page_url
                .join(action)
                .context("Failed to resolve form action")?,
            _ => page_url.clone(),
        };

        let is_submit = |field: &scraper::ElementRef| {
            let kind = field.value().attr("type");
            match field.value().name() {
                "button" => kind.is_none_or(|kind| kind == "submit"),
                _ => kind == Some("submit"),
            }
        };
        let to_pair = |field: scraper::ElementRef| {
            Some((
                field.value().attr("name")?.to_string(),
                field.value().attr("value").unwrap_or_default().to_string(),
            ))
        };

        let mut fields: Vec<(String, String)> = form
            .select(&field_selector)
            .filter(|field| {
                let kind = field.value().attr("type").unwrap_or_default();
                let unchecked =
                    matches!(kind, "checkbox" | "radio") && field.value().attr("checked").is_none();
                !unchecked && !is_submit(field)
            })
            .filter_map(to_pair)
            .collect();

        // A browser also sends the name of the submit button that was clicked
        if let Some((name, value)) = form
            .select(&field_selector)
            .find(is_submit)
            .and_then(to_pair)
        {
            if !fields.iter().any(|(n, _)| *n == name) {
                fields.push((name, value));
            }
        }

        Ok(Form { action, fields })
    }

    fn has_field(&self, name: &str) -> bool {
        self.fields.iter().any(|(n, _)| n == name)
    }

    fn set(&mut self, name: &str, value: &str) {
        match self.fields.iter_mut().find(|(n, _)| n == name) {
            Some(field) => field.1 = value.to_string(),
            None => self.fields.push((name.to_string(), value.to_string())),
        }
    }

    async fn submit(&self, client: &Client) -> Result<(Url, String)> {
        let r = client
            .post(self.action.clone())
            .form(&self.fields)
            .send()
            .await
            .with_context(|| format!("Failed to submit form to {}", self.action))?;
        let url = r.url().clone();
        let text = r.text().await.context("Failed to read response")?;

        Ok((url, text))
    }
}

/// Logs in, reusing the stored session if it is still valid. Credentials are
/// only read (or asked for) when a new login is needed.
pub async fn login(credentials_file: &Path, session_file: &Path, policy: Policy) -> Result<Client> {
    if session_available(session_file) {
        println!("Session available, loading...");

        let valid = match load_session(Policy::none(), false, session_file) {
            Ok(client) => verify(&client).await.is_ok(),
            Err(_) => false,
        };

        if valid {
            println!("Session loaded successfully!");

            return load_session(policy, true, session_file);
        } else {
            println!("Session invalid, logging in...");
        }
    }

    let credentials = Credentials::load(credentials_file)?;
    fresh_login(&credentials, session_file).await?;

    load_session(policy, true, session_file)
}

/// Logs in with `credentials` and stores the new session in `session_file`.
pub async fn fresh_login(credentials: &Credentials, session_file: &Path) -> Result<()> {
    let jar = Arc::new(Jar::default());
    let client = Client::builder()
        .cookie_provider(jar.clone())
        .build()
        .context("Could not build login client")?;

    let base_url = base_url()?;

    let pb = ProgressBar::new(4);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{bar:40.cyan/blue} {pos}/{len} {msg}")
            .context("Invalid progress bar template")?,
    );

    // Step 1: follow the SAML redirects to the identity provider
    pb.set_message("Loading identity provider");

    let r = client
        .get(base_url.join("saml.php")?)
        .send()
        .await
        .context("Failed to start SAML login")?;
    let mut url = r.url().clone();
    let mut text = r
        .text()
        .await
        .context("Failed to read identity provider page")?;

    let mut form = Form::parse(&url, &text).context("Unexpected identity provider page")?;

    // The IdP may first show a page that checks for browser local storage support
    if !form.has_field("j_username") && form.has_field("shib_idp_ls_supported") {
        (url, text) = form.submit(&client).await?;
        form = Form::parse(&url, &text).context("Unexpected identity provider page")?;
    }

    pb.inc(1);

    // Step 2: submit credentials
    pb.set_message("Submitting credentials");

    if !form.has_field("j_username") {
        anyhow::bail!(
            "Could not find login form on identity provider page {}",
            url
        );
    }
    form.set("j_username", &credentials.username);
    form.set("j_password", &credentials.password);
    (url, text) = form.submit(&client).await?;

    pb.inc(1);

    // Step 3: forward the SAML response to ILIAS
    pb.set_message("Confirming SAML response");

    let form = Form::parse(&url, &text)
        .ok()
        .filter(|form| form.has_field("SAMLResponse"))
        .context("Could not extract SAML response (probably wrong username/password)")?;
    let (url, _) = form.submit(&client).await?;

    pb.inc(1);

    // Step 4: make sure ILIAS accepted the login
    pb.set_message("Finalizing login");

    if url.path().ends_with("login.php") {
        anyhow::bail!("ILIAS did not accept the login (ended up at {})", url);
    }

    let cookies = jar
        .cookies(&base_url)
        .context("ILIAS did not set any session cookies")?;
    session_store(
        cookies.to_str().context("Invalid session cookies")?,
        session_file,
    )?;

    pb.inc(1);
    pb.finish_with_message("Login successful ✔");

    Ok(())
}
