//! The S3 bucket the database backups are kept in (backup.rs), away from this server: the bucket is made when it is
//! missing, a backup goes up in parts, and the newest ones stay. Its keys are read from .env (config.rs) and nothing
//! here logs them. Requests are signed by hand (AWS Signature Version 4: one HMAC chain over the request's text), so
//! the server carries no AWS SDK. Any store that speaks S3 works through S3_ENDPOINT.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use http::Method;
use sha2::{Digest, Sha256};

use crate::config::Config;

/// PART is how much of a backup goes up in one request. S3 takes 10,000 parts a file, so this allows 320 GB, and only
/// one part sits in memory.
const PART: u64 = 32 << 20;

/// FOLDER is where the backups are in the bucket. Only what is in it is ever listed or deleted, so a bucket can hold
/// other things too.
const FOLDER: &str = "annexone-backups/";

pub struct S3 {
    http: reqwest::Client,
    pub bucket: String,
    /// base is the bucket's address, without a / at its end; root its path, for a store that names the bucket there.
    base: String,
    host: String,
    root: String,
    region: String,
    key: String,
    secret: String,
    /// owner is the AWS account the bucket must belong to; blank: not checked.
    owner: String,
}

fn hex256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn mac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes a key of any length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// authorization signs one request: at is the time as 20261217T101500Z, path the path as it is sent, query its
/// parameters encoded and in order, body the body's SHA-256. The three signed headers are the ones every request has; owner, when
/// given, is a fourth: the account the bucket must be of.
#[allow(clippy::too_many_arguments)]
fn authorization(key: &str, secret: &str, region: &str, method: &str, host: &str, path: &str, query: &str, at: &str, body: &str, owner: &str) -> String {
    let day = &at[..8];
    let (more, line) = if owner.is_empty() { ("", String::new()) } else { (";x-amz-expected-bucket-owner", format!("x-amz-expected-bucket-owner:{owner}\n")) };
    let signed = format!("host;x-amz-content-sha256;x-amz-date{more}");
    let request = format!("{method}\n{path}\n{query}\nhost:{host}\nx-amz-content-sha256:{body}\nx-amz-date:{at}\n{line}\n{signed}\n{body}");
    let scope = format!("{day}/{region}/s3/aws4_request");
    let text = format!("AWS4-HMAC-SHA256\n{at}\n{scope}\n{}", hex256(request.as_bytes()));
    let k = [region, "s3", "aws4_request"].iter().fold(mac(format!("AWS4{secret}").as_bytes(), day), |k, part| mac(&k, part));
    format!("AWS4-HMAC-SHA256 Credential={key}/{scope}, SignedHeaders={signed}, Signature={}", hex::encode(mac(&k, &text)))
}

/// tag is the text of the first <name> of an S3 reply, which holds no nested ones of the names read here.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let rest = &xml[xml.find(&format!("<{name}>"))? + name.len() + 2..];
    Some(&rest[..rest.find(&format!("</{name}>"))?])
}

impl S3 {
    /// of is the store .env names, or None without its keys: backups then stay on this server.
    pub fn of(cfg: &Config, http: &reqwest::Client) -> Option<Self> {
        if cfg.aws_key.is_empty() || cfg.aws_secret.is_empty() {
            return None;
        }
        // A bucket's name is taken by one account of the whole world, so a name of this account's own is made when
        // .env gives none: always the same one, as it follows from the key.
        let bucket = if cfg.s3_bucket.is_empty() { format!("annexone-backups-{}", &hex256(cfg.aws_key.as_bytes())[..12]) } else { cfg.s3_bucket.clone() };
        let base = match cfg.s3_endpoint.trim_end_matches('/') {
            "" => format!("https://{bucket}.s3.{}.amazonaws.com", cfg.aws_region),
            e => format!("{e}/{bucket}"),
        };
        let (host, root) = base.split_once("://").map(|(_, r)| r.split_once('/').unwrap_or((r, "")))?;
        Some(Self {
            http: http.clone(),
            host: host.to_string(),
            root: if root.is_empty() { String::new() } else { format!("/{root}") },
            base: base.clone(),
            bucket,
            region: cfg.aws_region.clone(),
            key: cfg.aws_key.clone(),
            secret: cfg.aws_secret.clone(),
            owner: cfg.s3_owner.clone(),
        })
    }

    /// send makes one signed request and answers whatever S3 says. query is in the order of its names.
    async fn send(&self, method: &Method, key: &str, query: &[(&str, &str)], body: Vec<u8>) -> anyhow::Result<reqwest::Response> {
        let query = query.iter().map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v))).collect::<Vec<_>>().join("&");
        let (at, sum) = (chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string(), hex256(&body));
        // Keys are made here of plain letters, digits, - . and /, which an address holds as they are.
        let path = format!("{}/{key}", self.root);
        let auth = authorization(&self.key, &self.secret, &self.region, method.as_str(), &self.host, &path, &query, &at, &sum, &self.owner);
        let url = format!("{}/{key}{}{query}", self.base, if query.is_empty() { "" } else { "?" });
        let sent = self.http.request(method.clone(), url).header("x-amz-date", at).header("x-amz-content-sha256", sum).header("authorization", auth);
        // S3 refuses the request when the bucket of this name is another account's, so a backup never goes to a stranger's.
        let sent = if self.owner.is_empty() { sent } else { sent.header("x-amz-expected-bucket-owner", &self.owner) };
        // Without a body, its length still has to be said for a POST or a PUT.
        let sent = if body.is_empty() && *method != Method::GET && *method != Method::HEAD { sent.header("content-length", "0") } else { sent.body(body) };
        // The time holds for the whole reply, and a backup is read to its end only as fast as root downloads it.
        let limit = if *method == Method::GET && !key.is_empty() { 8 * 3600 } else { 900 };
        super::breaker::call("S3", sent.timeout(Duration::from_secs(limit))).await
    }

    /// call is send for a request that must succeed. A line that drops, or a busy S3, is tried three times.
    async fn call(&self, method: Method, key: &str, query: &[(&str, &str)], body: Vec<u8>) -> anyhow::Result<reqwest::Response> {
        let mut tries = 0;
        loop {
            tries += 1;
            let err = match self.send(&method, key, query, body.clone()).await {
                Ok(r) if r.status().is_success() => return Ok(r),
                Ok(r) => {
                    let (status, text) = (r.status(), r.text().await.unwrap_or_default());
                    let err = anyhow::anyhow!("S3 answered {status} {}: {}", tag(&text, "Code").unwrap_or("-"), tag(&text, "Message").unwrap_or("-"));
                    if !status.is_server_error() {
                        return Err(err);
                    }
                    err
                }
                Err(e) => e,
            };
            if tries == 3 {
                return Err(err);
            }
            tokio::time::sleep(Duration::from_secs(5 * tries)).await;
        }
    }

    /// ready makes the bucket when this account has none of its name. S3 keeps a new bucket closed to the public and
    /// encrypts what is put in it.
    async fn ready(&self) -> anyhow::Result<()> {
        let status = self.send(&Method::HEAD, "", &[], Vec::new()).await?.status();
        if status.is_success() {
            return Ok(());
        }
        if status.as_u16() != 404 {
            anyhow::bail!("bucket {}: S3 answered {status}; check the keys, AWS_REGION and S3_BUCKET in .env", self.bucket);
        }
        // us-east-1 is the one region S3 wants left out.
        let body = if self.region == "us-east-1" {
            String::new()
        } else {
            format!("<CreateBucketConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><LocationConstraint>{}</LocationConstraint></CreateBucketConfiguration>", self.region)
        };
        self.call(Method::PUT, "", &[], body.into_bytes()).await?;
        Ok(())
    }

    /// put keeps the file at path in the bucket as name, and answers the key it is under.
    pub async fn put(&self, name: &str, path: &Path) -> anyhow::Result<String> {
        self.ready().await?;
        let key = format!("{FOLDER}{name}");
        let started = self.call(Method::POST, &key, &[("uploads", "")], Vec::new()).await?.text().await?;
        let id = tag(&started, "UploadId").ok_or_else(|| anyhow::anyhow!("S3 gave no upload ID"))?.to_string();
        let res = self.put_parts(&key, &id, path).await;
        if res.is_err() {
            // Parts of an upload that was never finished are billed until it is dropped.
            let _ = self.call(Method::DELETE, &key, &[("uploadId", &id)], Vec::new()).await;
        }
        res.map(|()| key)
    }

    async fn put_parts(&self, key: &str, id: &str, path: &Path) -> anyhow::Result<()> {
        let mut f = std::fs::File::open(path)?;
        let (mut n, mut parts) = (0, String::new());
        loop {
            let mut part = Vec::new();
            (&mut f).take(PART).read_to_end(&mut part)?;
            if part.is_empty() && n > 0 {
                break;
            }
            n += 1;
            let r = self.call(Method::PUT, key, &[("partNumber", &n.to_string()), ("uploadId", id)], part).await?;
            let tag = r.headers().get("etag").and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow::anyhow!("S3 gave no tag for part {n}"))?;
            parts.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{tag}</ETag></Part>"));
        }
        let body = format!("<CompleteMultipartUpload xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{parts}</CompleteMultipartUpload>");
        // S3 may answer 200 and then say in the body that putting the parts together failed.
        let done = self.call(Method::POST, key, &[("uploadId", id)], body.into_bytes()).await?.text().await?;
        if tag(&done, "ETag").is_none() {
            anyhow::bail!("S3 could not finish the upload: {}", tag(&done, "Message").unwrap_or("-"));
        }
        Ok(())
    }

    /// get opens a stored file; its body is read piece by piece.
    pub async fn get(&self, key: &str) -> anyhow::Result<reqwest::Response> {
        self.call(Method::GET, key, &[], Vec::new()).await
    }

    pub async fn delete(&self, key: &str) -> anyhow::Result<()> {
        self.call(Method::DELETE, key, &[], Vec::new()).await.map(|_| ())
    }

    /// keys are the backups in the bucket's folder.
    pub async fn keys(&self) -> anyhow::Result<Vec<String>> {
        let xml = self.call(Method::GET, "", &[("list-type", "2"), ("prefix", FOLDER)], Vec::new()).await?.text().await?;
        Ok(xml.split("<Contents>").skip(1).filter_map(|c| tag(c, "Key")).filter(|k| k.starts_with(FOLDER) && k.ends_with(".zip")).map(str::to_string).collect())
    }

    /// keep_newest deletes all but the newest keep backups of the bucket's folder, and answers the keys that went. The
    /// names start with their time, so S3's order by name is the order they were made in.
    pub async fn keep_newest(&self, keep: usize) -> anyhow::Result<Vec<String>> {
        let mut keys = self.keys().await?;
        keys.sort();
        keys.truncate(keys.len().saturating_sub(keep));
        for k in &keys {
            self.delete(k).await?;
        }
        Ok(keys)
    }
}
