//! Email: the [`Mailer`] that sends it ([`SmtpMailer`] over lettre, or
//! [`MemoryMailer`] for tests), the links it carries and its texts.
//!
//! Mail is plain text: one line saying what the link is for, the link, and
//! "If this wasn't you, ignore this email." Links open the web app
//! (`WEB_URL`), which calls the account API.

use std::sync::Mutex;

use async_trait::async_trait;
use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

/// Sends one plain-text email.
#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, to: &str, subject: &str, body: &str) -> anyhow::Result<()>;
}

/// Sends through `SMTP_URL` as `SMTP_FROM`.
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl SmtpMailer {
    /// Parses the settings; connects only when sending. Errors name the
    /// variable (and never repeat the URL, which may hold a password).
    pub fn new(url: &str, from: &str) -> Result<SmtpMailer, String> {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(
                |_| "SMTP_URL isn't an SMTP URL such as smtps://user:pass@mail.example.com:465",
            )?
            .build();
        let from = from
            .parse::<Mailbox>()
            .map_err(|_| "SMTP_FROM isn't an address such as Velvet <velvet@example.com>")?;
        Ok(SmtpMailer { transport, from })
    }
}

#[async_trait]
impl Mailer for SmtpMailer {
    async fn send(&self, to: &str, subject: &str, body: &str) -> anyhow::Result<()> {
        let message = Message::builder()
            .from(self.from.clone())
            .to(to.parse::<Mailbox>()?)
            .subject(subject)
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_string())?;
        self.transport.send(message).await?;
        Ok(())
    }
}

/// One mail a [`MemoryMailer`] kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// Keeps every mail instead of sending it (tests).
#[derive(Default)]
pub struct MemoryMailer {
    sent: Mutex<Vec<Mail>>,
}

impl MemoryMailer {
    /// The mails so far, oldest first.
    pub fn sent(&self) -> Vec<Mail> {
        self.sent.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

#[async_trait]
impl Mailer for MemoryMailer {
    async fn send(&self, to: &str, subject: &str, body: &str) -> anyhow::Result<()> {
        self.sent
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(Mail {
                to: to.to_string(),
                subject: subject.to_string(),
                body: body.to_string(),
            });
        Ok(())
    }
}

/// `{web_url}/#/verify?token=<token>`.
pub fn verify_link(web_url: &str, token: &str) -> String {
    format!("{web_url}/#/verify?token={token}")
}

/// `{web_url}/#/reset?token=<token>`.
pub fn reset_link(web_url: &str, token: &str) -> String {
    format!("{web_url}/#/reset?token={token}")
}

/// `{web_url}/#/signup?invite=<code>`.
pub fn invite_link(web_url: &str, code: &str) -> String {
    format!("{web_url}/#/signup?invite={code}")
}

const IGNORE: &str = "If this wasn't you, ignore this email.";

/// Subject and body of a verification mail.
pub fn verify_mail(web_url: &str, token: &str) -> (&'static str, String) {
    let link = verify_link(web_url, token);
    (
        "Confirm your Velvet email address",
        format!("Open this link to confirm your email address for Velvet:\n\n{link}\n\n{IGNORE}\n"),
    )
}

/// Subject and body of a password reset mail.
pub fn reset_mail(web_url: &str, token: &str) -> (&'static str, String) {
    let link = reset_link(web_url, token);
    (
        "Reset your Velvet password",
        format!("Open this link to set a new Velvet password:\n\n{link}\n\n{IGNORE}\n"),
    )
}

/// Subject and body of the notice to an address someone tried to sign up
/// with again.
pub fn signup_notice() -> (&'static str, &'static str) {
    (
        "Someone tried to sign up for Velvet with your address",
        "If it was you, sign in instead. If it wasn't, ignore this email.\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_point_at_the_web_app() {
        let web = "https://velvet.example.com";
        assert_eq!(
            verify_link(web, "t"),
            "https://velvet.example.com/#/verify?token=t"
        );
        assert_eq!(
            reset_link(web, "t"),
            "https://velvet.example.com/#/reset?token=t"
        );
        assert_eq!(
            invite_link(web, "c"),
            "https://velvet.example.com/#/signup?invite=c"
        );
        let (subject, body) = reset_mail(web, "t");
        assert_eq!(subject, "Reset your Velvet password");
        assert!(body.contains("https://velvet.example.com/#/reset?token=t\n"));
        assert!(body.trim_end().ends_with(IGNORE));
    }

    #[test]
    fn smtp_settings_are_checked() {
        assert!(
            SmtpMailer::new("smtps://u:p@mail.example.com:465", "Velvet <p@example.com>").is_ok()
        );
        assert!(SmtpMailer::new("smtp://localhost:2525", "p@example.com").is_ok());
        let err = SmtpMailer::new("http://secret@mail.example.com", "p@example.com")
            .err()
            .unwrap();
        assert!(err.contains("SMTP_URL") && !err.contains("secret"), "{err}");
        let err = SmtpMailer::new("smtp://localhost", "not an address")
            .err()
            .unwrap();
        assert!(err.contains("SMTP_FROM"), "{err}");
    }
}
