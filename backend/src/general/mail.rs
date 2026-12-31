//! Email: plain text over SMTP (STARTTLS when the server offers it, TLS on 465), and the one-time codes it carries:
//! sign-up, password reset, a main device, deleting an account, changing a password signed in, the master console.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Attachment, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::Deserialize;

use super::util::{cmp_or, sha256_hex, spawn};
use super::web::{done, fail, Ctx, Res};
use super::A;
use crate::kv::Op;

pub const CODE_TTL: Duration = Duration::from_secs(10 * 60);
const CODE_WAIT: Duration = Duration::from_secs(60);
/// Five tries per code: a cap on codes is what keeps guessing a reset code from working in the end.
const CODE_ATTEMPTS: i64 = 5;
/// TRIES_IN_ALL is how many wrong tries from all clients end a sign-up or reset code (check_public_code).
const TRIES_IN_ALL: i64 = 25;
/// WRONG_A_DAY is how many wrong tries one address's codes of a purpose take in a day, whoever types them. Every new code starts
/// its tries again, and forty a day would else be a thousand guesses.
const WRONG_A_DAY: i64 = 50;
pub const CODES_A_DAY: i64 = 10;
/// CODES_TO_AN_EMAIL is the same for the codes anyone may ask for without signing in (sign-up, reset and a new server's root), whoever asks:
/// each asker has CODES_A_DAY, so one stranger cannot use up the day of the person whose email it is.
const CODES_TO_AN_EMAIL: i64 = 40;

/// LoginRefused means the mail server refused this server's own account, so the person's address is not at fault.
#[derive(Debug)]
pub struct LoginRefused(pub String);

impl std::fmt::Display for LoginRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the mail server refused the login: {}", self.0)
    }
}

impl std::error::Error for LoginRefused {}

/// SERVER is the mail server's name in its circuit breaker (breaker.rs).
const SERVER: &str = "the mail server";

/// refused says the mail server will never take this email: the address is wrong, or takes no mail. The server's own
/// login or its day's quota (5.4.5) refused is not that: those come right, and the email goes then.
pub fn refused(e: &anyhow::Error) -> bool {
    e.is::<lettre::address::AddressError>() || e.downcast_ref::<lettre::transport::smtp::Error>().is_some_and(|e| e.is_permanent() && !e.to_string().contains("5.4.5"))
}

async fn deliver(a: &A, m: Message) -> anyhow::Result<()> {
    super::breaker::ready(SERVER)?;
    let cfg = &a.cfg;
    let params = TlsParameters::new(cfg.smtp_host.clone())?;
    // Codes and this server's mail password never travel in the open: where the mail server says it has no TLS, or
    // someone on the way took that line out, the email fails. Only a development sink without a login may do without.
    let tls = match cfg.smtp_port {
        465 => Tls::Wrapper(params),
        _ if cfg.production || !cfg.smtp_user.is_empty() => Tls::Required(params),
        _ => Tls::Opportunistic(params),
    };
    let mut b = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&cfg.smtp_host).port(cfg.smtp_port).tls(tls).timeout(Some(Duration::from_secs(20)));
    if !cfg.smtp_user.is_empty() {
        b = b.credentials(Credentials::new(cfg.smtp_user.clone(), cfg.smtp_password.clone())).authentication(vec![Mechanism::Plain, Mechanism::Login]);
    }
    let sent = b.build().send(m).await;
    // A mail server that answers, if only to say no, is up.
    // Nor is it down when this side would not send the email: to an address the server says it cannot take, say.
    super::breaker::note(SERVER, sent.as_ref().err().is_none_or(|e| e.status().is_some() || e.is_client()));
    match sent {
        Ok(_) => Ok(()),
        Err(e) if e.status().is_some_and(|s| s.to_string().starts_with("535") || s.to_string().starts_with("534")) => Err(LoginRefused(e.to_string()).into()),
        Err(e) => Err(e.into()),
    }
}

fn builder(a: &A, to: &str, subject: &str) -> anyhow::Result<lettre::message::MessageBuilder> {
    Ok(Message::builder().from(format!("AnnexOne <{}>", a.cfg.smtp_from).parse()?).to(to.parse()?).subject(subject))
}

/// send sends one plain-text email. Without SMTP_HOST (development only; production refuses to start) it is only
/// logged.
pub async fn send(a: &A, to: &str, subject: &str, body: &str) -> anyhow::Result<()> {
    if a.cfg.smtp_host.is_empty() {
        tracing::info!("SMTP is not configured; email to {to}: {subject}");
        return Ok(());
    }
    let m = builder(a, to, subject)?.header(ContentType::TEXT_PLAIN).body(body.to_string())?;
    deliver(a, m).await
}

/// send_file sends plain text with one file attached (a bill's PDF).
pub async fn send_file(a: &A, to: &str, subject: &str, body: &str, name: &str, kind: &str, data: Vec<u8>) -> anyhow::Result<()> {
    if a.cfg.smtp_host.is_empty() {
        tracing::info!("SMTP is not configured; email to {to}: {subject}");
        return Ok(());
    }
    let part = Attachment::new(name.to_string()).body(data, ContentType::parse(kind)?);
    let m = builder(a, to, subject)?.multipart(MultiPart::mixed().singlepart(SinglePart::plain(body.to_string())).singlepart(part))?;
    deliver(a, m).await
}

pub fn code_key(purpose: &str, email: &str) -> String {
    format!("annexprime:otp:{purpose}:{}", sha256_hex(email))
}

fn code_hash(purpose: &str, email: &str, code: &str) -> String {
    sha256_hex(&format!("{purpose}\0{email}\0{code}"))
}

/// code_digits: the master console's sign-in takes 10 digits (the first one on a new server too), every other code 6.
pub fn code_digits(purpose: &str) -> usize {
    if purpose == "master" || purpose == "first" {
        10
    } else {
        6
    }
}

/// mask_email shows enough of an address to recognise it: y****7@gmail.com.
pub fn mask_email(email: &str) -> String {
    let Some(at) = email.rfind('@') else { return email.to_string() };
    if at < 1 {
        return email.to_string();
    }
    // By characters, not bytes: an address may hold letters of other scripts.
    let name: Vec<char> = email[..at].chars().collect();
    let last = if name.len() <= 2 { String::new() } else { name[name.len() - 1].to_string() };
    format!("{}****{last}{}", name[0], &email[at..])
}

/// CodeError is why a code could not be sent, with the status the API answers.
pub struct CodeError(pub u16, pub &'static str);

const UNAVAILABLE: CodeError = CodeError(503, "Verification service unavailable; try again");

/// new_code makes and emails a code for purpose (code_digits long) and returns what to tell the person.
pub async fn new_code(a: &A, purpose: &str, email: &str) -> Result<String, CodeError> {
    let key = code_key(purpose, email);
    let digits = code_digits(purpose);
    // Limits come before the account check, so asking twice answers alike for every address and tells no one who has
    // an account.
    match a.kv.one(Op::SetNx(format!("{key}:wait"), b"1".to_vec(), Some(CODE_WAIT))).await {
        Err(_) => return Err(UNAVAILABLE),
        Ok(v) if v.int() != 1 => return Err(CodeError(429, "Wait a minute before asking for another code")),
        _ => {}
    }
    match a.kv.one(Op::IncrWindow(format!("{key}:day"), 1, Duration::from_secs(24 * 3600))).await {
        Err(_) => return Err(UNAVAILABLE),
        Ok(v) if v.int() > if matches!(purpose, "reset" | "register" | "first") { CODES_TO_AN_EMAIL } else { CODES_A_DAY } => return Err(CodeError(429, "Too many codes for this email today. Try again tomorrow.")),
        _ => {}
    }
    let mut sent = format!("We sent a {digits}-digit code to {email}. It expires in 10 minutes.");
    if purpose == "master" || purpose == "first" {
        sent = format!("We sent a {digits}-digit code to {}. It expires in 10 minutes.", mask_email(email));
    }
    if purpose == "reset" {
        sent = format!("If an account uses {email}, we sent it a 6-digit code. It expires in 10 minutes.");
        match a.db.collection("users").count(bson::doc! {"email": email, "active": true}).await {
            Ok(n) if n > 0 => {}
            _ => return Ok(sent),
        }
    }
    let limit = 10u64.pow(digits as u32);
    // Rejection sampling keeps every code equally likely.
    let zone = u64::MAX - u64::MAX % limit;
    let n = loop {
        let x = getrandom::u64().expect("the system has random numbers");
        if x < zone {
            break x % limit;
        }
    };
    let code = format!("{n:0digits$}");
    let ops = vec![
        Op::Del(vec![key.clone()]),
        Op::HSet(key.clone(), vec![("hash".into(), code_hash(purpose, email, &code)), ("tries".into(), "0".into())]),
        Op::Expire(key.clone(), CODE_TTL),
    ];
    if a.kv.run(ops).await.is_err() {
        return Err(UNAVAILABLE);
    }
    let what = match purpose {
        "register" => "create your AnnexOne company",
        "reset" => "reset your AnnexOne password",
        "main" => "make a device your main AnnexOne device, the one that signs out your others",
        "delete" => "delete your AnnexOne account",
        "password" => "change your AnnexOne password",
        "master" => "sign in to the AnnexOne master console",
        // auth.rs open_first: the root account of a server that has none yet.
        "first" => "open the master console of your new AnnexOne server",
        // firms.rs: registering another company on the account.
        "firm-new" => "register another company on your AnnexOne account",
        p if p.starts_with("firm-password:") => "give a private company of your AnnexOne account a new password",
        // firms.rs: one company of the account, for good.
        p if p.starts_with("firm-delete:") => "delete a company and all its data from your AnnexOne account",
        _ => "",
    };
    let mut subject = format!("Your AnnexOne code: {code}");
    let mut text = format!("Your code to {what} is {code}.\r\n\r\nIt expires in 10 minutes. If you did not ask for it, ignore this email.\r\n");
    if purpose == "master" || purpose == "first" {
        // The subject stays without the code: a lock screen showing it would hand the console to whoever holds the
        // phone.
        subject = "Your AnnexOne master console sign-in code".into();
    }
    if purpose == "master" {
        text += "\r\nIf this was not you, change your password at once: the password was right.\r\n";
    }
    // Every code answers at once and is mailed in the background, so the page never waits for the mail server (which
    // would also show a reset's address has an account). A failed email frees the minute's wait, so asking again works
    // at once; the person sees only that no code came.
    let (a2, email) = (a.clone(), email.to_string());
    spawn("code email", async move {
        if let Err(e) = send(&a2, &email, &subject, &text).await {
            tracing::warn!("verification email to {email} failed: {e}");
            let _ = a2.kv.one(Op::Del(vec![key.clone(), format!("{key}:wait")])).await;
        }
    });
    Ok(sent)
}

/// room counts one email of a kind a business sends (who: the business, or the business and an address) and says
/// whether it still may: n a day. These emails go to any address someone typed, in AnnexOne's name. who is hashed, as it may
/// be what a stranger typed: kept as it came, a day of long ones would fill the Redis everybody's sign-ins are in.
pub async fn room(a: &A, what: &str, who: &str, n: i64) -> bool {
    a.kv.one(Op::IncrWindow(format!("annexprime:limit:{what}:{}", sha256_hex(who)), 1, Duration::from_secs(24 * 3600))).await.is_ok_and(|v| v.int() <= n)
}

/// mail_code emails a code for purpose and says so.
pub async fn mail_code(a: &A, purpose: &str, email: &str) -> Res {
    match new_code(a, purpose, email).await {
        Ok(sent) => done(200, &sent),
        Err(CodeError(status, msg)) => Err(fail(status, msg)),
    }
}

/// check_public_code is check_code where nobody is signed in (sign-up, password reset): each client has five tries of
/// its own, so somebody typing wrong codes for another person's address does not use up that person's. The code itself
/// ends after TRIES_IN_ALL from everywhere, which keeps guessing it from many addresses out of reach.
pub async fn check_public_code(a: &A, c: &Ctx, purpose: &str, email: &str, code: &str) -> Result<(), super::web::E> {
    let mine = tries_key(purpose, email, &c.ip);
    let n = a.kv.one(Op::IncrWindow(mine, 1, CODE_TTL)).await.map_err(|_| super::web::E::Http(503, "Verification service unavailable; try again".into()))?;
    if n.int() > CODE_ATTEMPTS {
        return Err(super::web::biz("Too many wrong codes; ask for a new one"));
    }
    let wrong = format!("{}:wrong", code_key(purpose, email));
    let day = a.kv.one(Op::Get(wrong.clone())).await.map_err(|_| super::web::E::Http(503, "Verification service unavailable; try again".into()))?;
    if day.int() >= WRONG_A_DAY {
        return Err(super::web::biz("Too many wrong codes for this email today. Try again tomorrow."));
    }
    let done = try_code(a, purpose, email, code, TRIES_IN_ALL).await;
    if matches!(&done, Err(super::web::E::Biz(_))) {
        let _ = a.kv.one(Op::IncrWindow(wrong, 1, Duration::from_secs(24 * 3600))).await;
    }
    done
}

fn tries_key(purpose: &str, email: &str, ip: &str) -> String {
    format!("{}:from:{}", code_key(purpose, email), super::util::net_of(ip))
}

/// check_code accepts a code once; five wrong tries cancel it.
pub async fn check_code(a: &A, purpose: &str, email: &str, code: &str) -> Result<(), super::web::E> {
    try_code(a, purpose, email, code, CODE_ATTEMPTS).await
}

async fn try_code(a: &A, purpose: &str, email: &str, code: &str, most: i64) -> Result<(), super::web::E> {
    let trimmed = code.trim();
    let want = if trimmed.len() == code_digits(purpose) { code_hash(purpose, email, trimmed) } else { String::new() };
    let res = a.kv.one(Op::CheckCode(code_key(purpose, email), want, most)).await.map_err(|_| super::web::E::Http(503, "Verification service unavailable; try again".into()))?;
    match res.int() {
        0 => Ok(()),
        -1 => Err(super::web::biz("The code has expired; ask for a new one")),
        -2 => Err(super::web::biz("Too many wrong codes; ask for a new one")),
        _ => Err(super::web::biz("The code is incorrect")),
    }
}

/// send_otp emails a 6-digit code for sign-up ("register") or a password reset ("reset"). A reset code goes only to
/// an existing account, but the reply is the same either way.
pub async fn send_otp(a: A, c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        email: String,
        login: String,
        purpose: String,
        username: String,
        slug: String,
        gstin: String,
    }
    let x: In = c.json().unwrap_or_default();
    let (email, login) = (x.email.trim().to_lowercase(), x.login.trim().to_lowercase());
    // Each asker's own codes a day for one address or username, before the address's own limits (new_code).
    let asked = if x.purpose == "reset" { cmp_or(&[&email, &login]) } else { &email };
    if !room(&a, "codes", &format!("{}:{asked}", super::util::net_of(&c.ip)), CODES_A_DAY).await {
        return Err(fail(429, "Too many codes for this email today. Try again tomorrow."));
    }
    if x.purpose == "reset" {
        let target = cmp_or(&[&email, &login]).to_string();
        if target.is_empty() {
            return Err(fail(400, "Enter your email or username"));
        }
        let by_email = super::auth::valid_email(&target);
        if !by_email && (target.contains('@') || !super::auth::username_ok(&target)) {
            return Err(fail(400, "Enter a valid email or username"));
        }
        {
            // Username provided: resolve the owner's email silently if present; preserve the non-enumerating reply
            // otherwise. The reply names the username, never the email behind it: anyone may type a username here,
            // and the account's address is not theirs to learn. The wait between codes is counted on the username
            // itself, before it is looked up, so asking twice answers alike whether or not an account has it; the
            // email's own limits then answer nothing back. A typed email waits the same way, on what was typed: a wait
            // on the account's own address would say which address a username just sent its code to.
            match a.kv.one(Op::SetNx(format!("{}:wait", code_key("reset-name", &target)), b"1".to_vec(), Some(CODE_WAIT))).await {
                Err(_) => return Err(fail(503, "Verification service unavailable; try again")),
                Ok(v) if v.int() != 1 => return Err(fail(429, "Wait a minute before asking for another code")),
                _ => {}
            }
            let to = if by_email { target.clone() } else { super::auth::find_login_target(&a, &target).await.map(|(u, _, _)| u.email).unwrap_or_default() };
            if !to.is_empty() {
                match new_code(&a, &x.purpose, &to).await {
                    // A new code brings its asker new tries.
                    Ok(_) => {
                        let _ = a.kv.one(Op::Del(vec![tries_key(&x.purpose, &to, &c.ip)])).await;
                    }
                    Err(CodeError(status, msg)) => {
                        tracing::warn!("reset code: {msg}");
                        if status == 503 {
                            return Err(fail(status, msg));
                        }
                    }
                }
            }
            return done(200, &format!("If an account uses {target}, we sent a 6-digit code to its email. It expires in 10 minutes."));
        }
    }
    if !super::auth::valid_email(&email) || x.purpose != "register" {
        return Err(fail(400, "Enter a valid email"));
    }
    let words = super::auth::taken(&a, &x.username.trim().to_lowercase(), &x.slug.trim().to_lowercase(), &x.gstin.trim().to_uppercase()).await?;
    if !words.is_empty() {
        return Err(fail(409, words));
    }
    let sent = mail_code(&a, &x.purpose, &email).await;
    if sent.is_ok() {
        let _ = a.kv.one(Op::Del(vec![tries_key(&x.purpose, &email, &c.ip)])).await;
    }
    sent
}
