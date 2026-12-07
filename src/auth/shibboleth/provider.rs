use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use reqwest::{Client, redirect::Policy};

use crate::auth::{
    provider::{AuthProvider, AuthProviderFactory},
    shibboleth::{
        credentials::Credentials,
        login::{fresh_login, login},
        session_store::load_session,
    },
};

#[derive(Clone, Debug)]
pub struct ShibbolethAuthProvider {
    credentials_file: PathBuf,
    session_file: PathBuf,
}

#[async_trait::async_trait]
impl AuthProvider for ShibbolethAuthProvider {
    async fn authenticate(&self, policy: Policy) -> Result<Client> {
        login(&self.credentials_file, &self.session_file, policy)
            .await
            .context("Failed to authenticate with Shibboleth")
    }

    async fn authed_client(&self, policy: Policy) -> Result<Client> {
        load_session(policy, false, &self.session_file)
    }

    async fn login(&self) -> Result<()> {
        let credentials = Credentials::from_env_or_ask()?;
        fresh_login(&credentials, &self.session_file)
            .await
            .context("Failed to authenticate with Shibboleth")?;
        credentials.save(&self.credentials_file)
    }

    fn arc_clone(&self) -> Arc<dyn AuthProvider> {
        Arc::new(self.clone())
    }
}

impl AuthProviderFactory for ShibbolethAuthProvider {
    fn new(config_dir: PathBuf, session_file: PathBuf) -> Self {
        ShibbolethAuthProvider {
            credentials_file: config_dir.join("credentials.toml"),
            session_file,
        }
    }
}
