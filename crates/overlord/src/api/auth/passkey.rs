//! The WebAuthn ceremonies, verified by webauthn-rs: the relying party is the web app's RP ID and its one passkey
//! origin, user verification is required in both ceremonies, and a ceremony's state waits in its challenge row
//! (`challenges`) between the options and the browser's answer. The options and the answers are the standard WebAuthn
//! JSON the browser's `PublicKeyCredential.parse…FromJSON` and `toJSON` speak.

use overlord_core::Error;
use webauthn_rs::prelude::{
    AuthenticationResult, Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Url, Uuid, Webauthn, WebauthnBuilder,
};
use webauthn_rs_proto::{
    AllowCredentials, AttestationConveyancePreference, AuthenticatorSelectionCriteria,
    AuthenticatorTransport, CredentialProtectionPolicy, PublicKeyCredentialCreationOptions,
    PublicKeyCredentialDescriptor, PublicKeyCredentialRequestOptions, ResidentKeyRequirement,
    UserVerificationPolicy,
};

use super::challenges::CHALLENGE_SECONDS;
use crate::api::schema;
use crate::api::web::WebDeps;
use crate::digest::base64url;
use crate::digest::sha256;

/// Why a ceremony failed: refused in words the browser is shown, or a failure of this server's own.
#[derive(Debug)]
pub enum PasskeyError {
    Refused(String),
    Crash(Error),
}

/// A ceremony begun: the options the browser takes, their challenge (the key of the row the state waits in), and the
/// state webauthn-rs finishes it from, as JSON.
#[derive(Debug)]
pub struct Started<O> {
    pub options: O,
    pub challenge: String,
    pub state: String,
}

fn verification(policy: UserVerificationPolicy) -> schema::UserVerification {
    match policy {
        UserVerificationPolicy::Required => schema::UserVerification::Required,
        UserVerificationPolicy::Preferred => schema::UserVerification::Preferred,
        UserVerificationPolicy::Discouraged_DO_NOT_USE => schema::UserVerification::Discouraged,
    }
}

fn resident_key(requirement: ResidentKeyRequirement) -> schema::ResidentKey {
    match requirement {
        ResidentKeyRequirement::Required => schema::ResidentKey::Required,
        ResidentKeyRequirement::Preferred => schema::ResidentKey::Preferred,
        ResidentKeyRequirement::Discouraged => schema::ResidentKey::Discouraged,
    }
}

fn transport(one: &AuthenticatorTransport) -> schema::Transport {
    match one {
        AuthenticatorTransport::Usb => schema::Transport::Usb,
        AuthenticatorTransport::Nfc => schema::Transport::Nfc,
        AuthenticatorTransport::Ble => schema::Transport::Ble,
        AuthenticatorTransport::Internal => schema::Transport::Internal,
        AuthenticatorTransport::Hybrid => schema::Transport::Hybrid,
        AuthenticatorTransport::Test => schema::Transport::Test,
        AuthenticatorTransport::Unknown => schema::Transport::Unknown,
    }
}

fn descriptor(
    id: &[u8],
    transports: Option<&Vec<AuthenticatorTransport>>,
) -> schema::CredentialDescriptor {
    schema::CredentialDescriptor {
        id: base64url(id),
        type_: schema::RegisterOptionsPubKeyCredParamsItemType::PublicKey,
        transports: transports.map(|all| all.iter().map(transport).collect()),
    }
}

fn selection(chosen: &AuthenticatorSelectionCriteria) -> schema::AuthenticatorSelection {
    schema::AuthenticatorSelection {
        resident_key: chosen.resident_key.map(resident_key),
        require_resident_key: chosen.require_resident_key,
        user_verification: verification(chosen.user_verification),
    }
}

fn protection(policy: CredentialProtectionPolicy) -> schema::CredentialProtectionPolicy {
    match policy {
        CredentialProtectionPolicy::UserVerificationOptional => {
            schema::CredentialProtectionPolicy::UserVerificationOptional
        }
        CredentialProtectionPolicy::UserVerificationOptionalWithCredentialIDList => {
            schema::CredentialProtectionPolicy::UserVerificationOptionalWithCredentialIDList
        }
        CredentialProtectionPolicy::UserVerificationRequired => {
            schema::CredentialProtectionPolicy::UserVerificationRequired
        }
    }
}

fn attestation(preference: &AttestationConveyancePreference) -> schema::Attestation {
    match preference {
        AttestationConveyancePreference::None => schema::Attestation::None,
        AttestationConveyancePreference::Indirect => schema::Attestation::Indirect,
        AttestationConveyancePreference::Direct => schema::Attestation::Direct,
    }
}

/// The registration options as the API answers them: webauthn-rs's own, field for field.
fn register_options(options: &PublicKeyCredentialCreationOptions) -> schema::RegisterOptions {
    let user = &options.user;
    schema::RegisterOptions {
        rp: schema::Rp {
            id: options.rp.id.clone(),
            name: options.rp.name.clone(),
        },
        user: schema::User {
            display_name: user.display_name.clone(),
            id: base64url(&user.id),
            name: user.name.clone(),
        },
        challenge: base64url(&options.challenge),
        pub_key_cred_params: options
            .pub_key_cred_params
            .iter()
            .map(|one| schema::RegisterOptionsPubKeyCredParamsItem {
                alg: one.alg,
                type_: schema::RegisterOptionsPubKeyCredParamsItemType::PublicKey,
            })
            .collect(),
        timeout: options.timeout,
        exclude_credentials: options.exclude_credentials.as_ref().map(
            |all: &Vec<PublicKeyCredentialDescriptor>| {
                all.iter()
                    .map(|one| descriptor(&one.id, one.transports.as_ref()))
                    .collect()
            },
        ),
        authenticator_selection: options.authenticator_selection.as_ref().map(selection),
        attestation: options.attestation.as_ref().map(attestation),
        extensions: options
            .extensions
            .as_ref()
            .map(|extensions| schema::RegistrationExtensions {
                credential_protection_policy: extensions
                    .cred_protect
                    .as_ref()
                    .map(|c| protection(c.credential_protection_policy)),
                enforce_credential_protection_policy: extensions
                    .cred_protect
                    .as_ref()
                    .and_then(|c| c.enforce_credential_protection_policy),
                uvm: extensions.uvm,
                cred_props: extensions.cred_props,
            }),
    }
}

/// The login options as the API answers them: webauthn-rs's own, field for field.
fn login_options(options: &PublicKeyCredentialRequestOptions) -> schema::LoginOptions {
    schema::LoginOptions {
        challenge: base64url(&options.challenge),
        timeout: options.timeout,
        rp_id: options.rp_id.clone(),
        allow_credentials: options
            .allow_credentials
            .iter()
            .map(|one: &AllowCredentials| descriptor(&one.id, one.transports.as_ref()))
            .collect(),
        user_verification: verification(options.user_verification),
        extensions: options
            .extensions
            .as_ref()
            .map(|extensions| schema::LoginExtensions {
                uvm: extensions.uvm,
            }),
    }
}

/// The relying party a ceremony runs against: `web`'s RP ID, its passkey origin and nothing else (no subdomain, no
/// other port), challenges as long-lived as their rows.
#[derive(Debug)]
pub struct RelyingParty(Webauthn);

/// The user handle a subject's first passkey carries: stable, so every passkey of the one subject is one account to
/// the authenticator. A passkey keeps the handle it was registered with (`passkeys::user_handle_of`), even once its
/// subject is renamed.
pub fn subject_user_handle(subject: &str) -> Uuid {
    let digest = sha256(subject.as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(digest.get(..16).unwrap_or(&[0; 16]));
    Uuid::from_bytes(bytes)
}

fn internal(what: &str, e: impl std::fmt::Display) -> Error {
    Error::internal(format!("{what}: {e}"))
}

impl RelyingParty {
    /// The relying party `web` configures; an RP ID that is not the origin's domain (or a suffix of it) is a
    /// configuration error.
    pub fn of(web: &WebDeps) -> Result<RelyingParty, Error> {
        let origin = Url::parse(&web.origin).map_err(|e| {
            Error::internal(format!(
                "the passkey origin {} is not a URL: {e}",
                web.origin
            ))
        })?;
        let built = WebauthnBuilder::new(&web.rp_id, &origin)
            .and_then(|b| {
                b.rp_name("overlord")
                    .timeout(std::time::Duration::from_secs_f64(CHALLENGE_SECONDS))
                    .build()
            })
            .map_err(|e| {
                Error::internal(format!(
                    "the passkey RP ID {} does not fit the origin {}: {e}",
                    web.rp_id, web.origin
                ))
            })?;
        Ok(RelyingParty(built))
    }

    /// Begin registering a passkey of `subject` under `user_handle`; `existing` are excluded, so an authenticator holding
    /// one of them declines.
    pub fn start_registration(
        &self,
        subject: &str,
        user_handle: Uuid,
        existing: &[Passkey],
    ) -> Result<Started<schema::RegisterOptions>, Error> {
        let exclude = existing.iter().map(|p| p.cred_id().clone()).collect();
        let (options, state) = self
            .0
            .start_passkey_registration(user_handle, subject, subject, Some(exclude))
            .map_err(|e| internal("no registration options", e))?;
        let mut options = options.public_key;
        // A discoverable passkey if the authenticator can make one: the sign-in page's autofill offers only those. The
        // ceremony's state does not read this hint.
        if let Some(selection) = options.authenticator_selection.as_mut() {
            selection.resident_key = Some(ResidentKeyRequirement::Preferred);
        }
        Ok(Started {
            challenge: base64url(&options.challenge),
            options: register_options(&options),
            state: serde_json::to_string(&state).map_err(|e| internal("registration state", e))?,
        })
    }

    /// Verify the browser's registration against the state its options left.
    pub fn finish_registration(
        &self,
        credential: &RegisterPublicKeyCredential,
        state: &str,
    ) -> Result<Passkey, PasskeyError> {
        let state: PasskeyRegistration = serde_json::from_str(state)
            .map_err(|e| PasskeyError::Crash(internal("registration state", e)))?;
        self.0
            .finish_passkey_registration(credential, &state)
            .map_err(|e| PasskeyError::Refused(format!("the passkey did not verify: {e}")))
    }

    /// Begin a login with one of `passkeys` (at least one).
    pub fn start_authentication(
        &self,
        passkeys: &[Passkey],
    ) -> Result<Started<schema::LoginOptions>, Error> {
        let (options, state) = self
            .0
            .start_passkey_authentication(passkeys)
            .map_err(|e| internal("no login options", e))?;
        let options = options.public_key;
        Ok(Started {
            challenge: base64url(&options.challenge),
            options: login_options(&options),
            state: serde_json::to_string(&state)
                .map_err(|e| internal("authentication state", e))?,
        })
    }

    /// Verify the browser's assertion against the state its options left: the credential is one they allowed, the
    /// origin, RP ID, challenge, user presence and verification, and the signature.
    pub fn finish_authentication(
        &self,
        credential: &PublicKeyCredential,
        state: &str,
    ) -> Result<AuthenticationResult, PasskeyError> {
        let state: PasskeyAuthentication = serde_json::from_str(state)
            .map_err(|e| PasskeyError::Crash(internal("authentication state", e)))?;
        self.0
            .finish_passkey_authentication(credential, &state)
            .map_err(|e| PasskeyError::Refused(format!("the passkey did not verify: {e}")))
    }
}

/// A passkey's row key: its credential id, base64url.
pub fn credential_key(passkey: &Passkey) -> String {
    base64url(passkey.cred_id())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;
    use webauthn_rs_proto::{
        AllowCredentials, AuthenticatorTransport, PublicKeyCredentialRequestOptions,
        RequestAuthenticationExtensions,
    };

    use super::*;

    fn party() -> Webauthn {
        let origin = Url::parse("https://workspace.test").unwrap();
        WebauthnBuilder::new("workspace.test", &origin)
            .unwrap()
            .rp_name("overlord")
            .build()
            .unwrap()
    }

    #[test]
    fn registration_options_write_what_webauthn_rs_writes() {
        let existing = vec![vec![1_u8, 2, 3], vec![9_u8; 16]];
        let (options, _) = party()
            .start_passkey_registration(subject_user_handle("user"), "user", "user", Some(existing))
            .unwrap();
        let mut options = options.public_key;
        options
            .authenticator_selection
            .as_mut()
            .unwrap()
            .resident_key = Some(ResidentKeyRequirement::Preferred);
        assert_eq!(
            serde_json::to_value(register_options(&options)).unwrap(),
            serde_json::to_value(&options).unwrap()
        );
    }

    #[test]
    fn login_options_write_what_webauthn_rs_writes() {
        let options = PublicKeyCredentialRequestOptions {
            challenge: vec![7; 32],
            timeout: Some(300_000),
            rp_id: "workspace.test".to_owned(),
            allow_credentials: vec![AllowCredentials {
                type_: "public-key".to_owned(),
                id: vec![4, 5, 6],
                transports: Some(vec![
                    AuthenticatorTransport::Internal,
                    AuthenticatorTransport::Hybrid,
                ]),
            }],
            user_verification: UserVerificationPolicy::Required,
            hints: None,
            extensions: Some(RequestAuthenticationExtensions {
                appid: None,
                uvm: Some(true),
                hmac_get_secret: None,
            }),
        };
        let typed = serde_json::to_value(login_options(&options)).unwrap();
        assert_eq!(typed, serde_json::to_value(&options).unwrap());
        assert_eq!(
            typed.pointer("/allowCredentials/0/transports"),
            Some(&json!(["internal", "hybrid"]))
        );
    }
}
