//! Shared browser lifecycle for CLI checks and MCP. A session owns the browser,
//! while each check receives its own isolated context.
use crate::capture::{CapturedImage, Opts, Session, Viewport};
use anyhow::{Result, anyhow};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::{Mutex, Semaphore};
pub(crate) struct Engine {
    chrome: Option<PathBuf>,
    sessions: Mutex<std::collections::HashMap<String, Arc<Session>>>,
    pub(crate) permits: Semaphore,
}

/// Cache key for the default temp-profile session.
const DEFAULT_SESSION: &str = "";

impl Engine {
    pub(crate) fn new(chrome: Option<PathBuf>) -> Self {
        Self {
            chrome,
            sessions: Mutex::new(std::collections::HashMap::new()),
            permits: Semaphore::new(4),
        }
    }

    pub(crate) async fn session(&self, name: Option<&str>) -> Result<Arc<Session>> {
        let key = name.unwrap_or(DEFAULT_SESSION).to_owned();
        let mut sessions = self.sessions.lock().await;
        if sessions
            .get(&key)
            .is_some_and(|session| !session.is_healthy())
        {
            sessions.remove(&key);
        }
        if let Some(session) = sessions.get(&key) {
            return Ok(Arc::clone(session));
        }
        let launched = if key.is_empty() {
            Arc::new(
                Session::launch(self.chrome.clone(), Viewport::desktop())
                    .await?
                    .mcp_server(),
            )
        } else {
            let dir = crate::capture::resolve_session_dir(&key)?;
            Arc::new(
                Session::launch_with_profile(self.chrome.clone(), Viewport::desktop(), dir).await?,
            )
        };
        sessions.insert(key, Arc::clone(&launched));
        Ok(launched)
    }

    pub(crate) async fn capture(
        &self,
        session_name: Option<&str>,
        url: &str,
        opts: &Opts,
    ) -> Result<CapturedImage> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| anyhow!("capture queue closed"))?;
        let session = self.session(session_name).await?;
        let result = session.capture(url, opts).await;
        if result.is_err() && !session.is_healthy() {
            let mut current = self.sessions.lock().await;
            let key = session_name.unwrap_or(DEFAULT_SESSION);
            if current
                .get(key)
                .is_some_and(|candidate| Arc::ptr_eq(candidate, &session))
            {
                current.remove(key);
            }
        }
        result
    }

    pub(crate) async fn close(&self) {
        let sessions = std::mem::take(&mut *self.sessions.lock().await);
        for (_, session) in sessions {
            if let Ok(session) = Arc::try_unwrap(session) {
                session.close().await;
            }
        }
    }
}
