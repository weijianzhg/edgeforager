//! The caller supplies only an idempotency key. IAM and the stack fix the
//! region, template, role and number of instances.
use anyhow::{Context, Result, ensure};
use aws_credential_types::Credentials;
use aws_sigv4::{
    http_request::{SignableBody, SignableRequest, SigningSettings, sign},
    sign::v4,
};
use lambda_runtime::{LambdaEvent, service_fn};
use reqwest::{Client, Request};
use serde::{Deserialize, Serialize};
use std::{
    env,
    time::{Duration, SystemTime},
};

const REGION: &str = "eu-west-1";
const ENDPOINT: &str = "https://ec2.eu-west-1.amazonaws.com/";
const FORM: &str = "application/x-www-form-urlencoded; charset=utf-8";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    request: String,
}
#[derive(Serialize, Debug)]
struct Host {
    instance: String,
    zone: String,
}
fn hex(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn request(
    client: &Client,
    event: &Event,
    template: &str,
    version: &str,
    credentials: Credentials,
) -> Result<Request> {
    ensure!(
        event.request.len() == 32 && hex(&event.request),
        "Expected a 32-character request ID"
    );
    ensure!(
        template.strip_prefix("lt-").is_some_and(hex)
            && version.parse::<u64>().is_ok_and(|v| v > 0)
            && version.bytes().all(|b| b.is_ascii_digit()),
        "Invalid launch template"
    );
    let body = format!(
        "Action=RunInstances&Version=2016-11-15&LaunchTemplate.LaunchTemplateId={template}&LaunchTemplate.Version={version}&MinCount=1&MaxCount=1&ClientToken=ef-{}",
        event.request
    );
    let identity = credentials.into();
    let params = v4::SigningParams::builder()
        .identity(&identity)
        .region(REGION)
        .name("ec2")
        .time(SystemTime::now())
        .settings(SigningSettings::default())
        .build()?
        .into();
    let signed = SignableRequest::new(
        "POST",
        ENDPOINT,
        [("content-type", FORM)].into_iter(),
        SignableBody::Bytes(body.as_bytes()),
    )?;
    let (instructions, _) = sign(signed, &params)?.into_parts();
    let mut builder = client.post(ENDPOINT).header("content-type", FORM);
    for (name, value) in instructions.headers() {
        builder = builder.header(name, value);
    }
    Ok(builder.body(body).build()?)
}
fn response(xml: &str) -> Result<Host> {
    let doc = roxmltree::Document::parse(xml)?;
    let instances = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("instancesSet"))
        .context("No instances")?;
    let mut rows = instances.children().filter(|n| n.has_tag_name("item"));
    let host = rows.next().context("No instance")?;
    ensure!(rows.next().is_none(), "Unexpected instance count");
    let instance = host
        .children()
        .find(|n| n.has_tag_name("instanceId"))
        .and_then(|n| n.text())
        .context("Missing instance ID")?;
    let zone = host
        .children()
        .find(|n| n.has_tag_name("placement"))
        .and_then(|p| p.children().find(|n| n.has_tag_name("availabilityZone")))
        .and_then(|n| n.text())
        .context("Missing zone")?;
    ensure!(
        instance.strip_prefix("i-").is_some_and(hex)
            && zone
                .strip_prefix(REGION)
                .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase()),
        "Unexpected instance or zone"
    );
    Ok(Host {
        instance: instance.into(),
        zone: zone.into(),
    })
}
async fn launch(event: LambdaEvent<Event>) -> Result<Host, lambda_runtime::Error> {
    ensure_region()?;
    let credentials = Credentials::new(
        env::var("AWS_ACCESS_KEY_ID")?,
        env::var("AWS_SECRET_ACCESS_KEY")?,
        Some(env::var("AWS_SESSION_TOKEN")?),
        None,
        "lambda",
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(35))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let req = request(
        &client,
        &event.payload,
        &env::var("TEMPLATE")?,
        &env::var("VERSION")?,
        credentials,
    )?;
    let xml = client
        .execute(req)
        .await?
        .error_for_status()?
        .text()
        .await?;
    Ok(response(&xml)?)
}
fn ensure_region() -> Result<()> {
    ensure!(
        env::var("AWS_REGION")? == REGION,
        "Launcher must run in Ireland"
    );
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), lambda_runtime::Error> {
    lambda_runtime::run(service_fn(launch)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_launch_and_stable_client_token() -> Result<()> {
        let client = Client::new();
        let build = |key: &str| {
            request(
                &client,
                &Event {
                    request: key.into(),
                },
                "lt-abc",
                "3",
                Credentials::new("test", "test", Some("token".into()), None, "test"),
            )
        };
        let id = "0123456789abcdef0123456789abcdef";
        let req = build(id)?;
        assert_eq!(req.url().as_str(), ENDPOINT);
        assert_eq!(req.headers()["x-amz-security-token"], "token");
        assert!(
            req.headers()["authorization"]
                .to_str()?
                .contains("/eu-west-1/ec2/aws4_request")
        );
        let body = req.body().unwrap().as_bytes().unwrap();
        assert_eq!(body,format!("Action=RunInstances&Version=2016-11-15&LaunchTemplate.LaunchTemplateId=lt-abc&LaunchTemplate.Version=3&MinCount=1&MaxCount=1&ClientToken=ef-{id}").as_bytes());
        assert_eq!(body, build(id)?.body().unwrap().as_bytes().unwrap());
        for bad in ["", "abc", &id.to_uppercase(), &format!("{id}&MaxCount=2")] {
            assert!(build(bad).is_err());
        }
        assert!(
            serde_json::from_value::<Event>(
                serde_json::json!({"request":id,"template":"override"})
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn returns_only_the_instance_and_zone() -> Result<()> {
        let item = "<item><instanceId>i-abc</instanceId><placement><availabilityZone>eu-west-1a</availabilityZone></placement></item>";
        let reply = |s: &str| {
            format!(
                r#"<RunInstancesResponse xmlns="http://ec2.amazonaws.com/doc/2016-11-15/"><instancesSet>{s}</instancesSet></RunInstancesResponse>"#
            )
        };
        assert_eq!(
            serde_json::to_value(response(&reply(item))?)?,
            serde_json::json!({"instance":"i-abc","zone":"eu-west-1a"})
        );
        assert!(response(&reply("")).is_err());
        assert!(response(&reply(&item.repeat(2))).is_err());
        assert!(response(&reply(&item.replace("eu-west-1a", "us-west-2a"))).is_err());
        Ok(())
    }
}
