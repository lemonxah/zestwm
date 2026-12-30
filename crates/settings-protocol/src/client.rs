use crate::{Changes, Description, INTERFACE, PATH};
use serde_json::Value;
use std::time::Duration;
use zbus::proxy::{Builder, CacheProperties};
use zbus::{Connection, DBusError, Error, Proxy};

const PATIENCE: Duration = Duration::from_secs(20);

pub fn text(error: Error) -> String {
    match &error {
        Error::MethodError(_, Some(reason), _) => reason.clone(),
        Error::FDO(inner) => inner
            .description()
            .map_or_else(|| error.to_string(), str::to_owned),
        _ => error.to_string(),
    }
}

pub async fn proxy(bus: &Connection, name: &str) -> Result<Proxy<'static>, String> {
    Builder::new(bus)
        .destination(name.to_owned())
        .path(PATH)
        .interface(INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(text)
}

pub async fn describe(bus: &Connection, name: &str) -> Result<Description, String> {
    let proxy = proxy(bus, name).await?;
    let answer = tokio::time::timeout(PATIENCE, proxy.call::<_, _, String>("Describe", &()));
    let answer = answer
        .await
        .map_err(|_| format!("{name} does not answer"))?
        .map_err(text)?;
    Description::read(answer.as_bytes())
}

pub async fn apply(bus: &Connection, name: &str, changes: &Changes) -> Result<(), String> {
    let changes = serde_json::to_string(changes).map_err(|error| error.to_string())?;
    let proxy = proxy(bus, name).await?;
    proxy.call("Apply", &(changes,)).await.map_err(text)
}

pub async fn run(bus: &Connection, name: &str, action: &str) -> Result<(), String> {
    let proxy = proxy(bus, name).await?;
    proxy.call("Run", &(action,)).await.map_err(text)
}

pub async fn ask(bus: &Connection, name: &str, question: &Value) -> Result<Value, String> {
    let proxy = proxy(bus, name).await?;
    let question = (question.to_string(),);
    let answer = tokio::time::timeout(PATIENCE, proxy.call::<_, _, String>("Ask", &question));
    let answer = answer
        .await
        .map_err(|_| format!("{name} does not answer"))?
        .map_err(text)?;
    serde_json::from_str(&answer).map_err(|error| error.to_string())
}
