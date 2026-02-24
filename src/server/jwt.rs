use crate::config;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use rocket::request::{self, FromRequest, Request};
use rocket::serde::json::Json;
use rocket::serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
struct Claims {
    exp: usize,
}

pub fn is_valid_token(token: &str) -> Result<bool, config::ConfigError> {
    let secret = config::app_secret()?;

    let validation = Validation::new(Algorithm::HS256);

    let token = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    );

    Ok(token.is_ok())
}

pub struct Token(());

#[rocket::async_trait]
impl<'r> FromRequest<'r> for Token {
    type Error = ();

    async fn from_request(request: &'r Request<'_>) -> request::Outcome<Self, Self::Error> {
        let keys: Vec<_> = request.headers().get("Authorization").collect();
        if keys.len() != 1 {
            return request::Outcome::Error((rocket::http::Status::Unauthorized, ()));
        }

        let Some(key) = keys[0].strip_prefix("Bearer ") else {
            return request::Outcome::Error((rocket::http::Status::Unauthorized, ()));
        };

        let valid = match is_valid_token(key) {
            Ok(valid) => valid,
            Err(err) => {
                error!("Token validation failed due to invalid config: {err}");
                return request::Outcome::Error((rocket::http::Status::InternalServerError, ()));
            }
        };

        if valid {
            request::Outcome::Success(Token(()))
        } else {
            request::Outcome::Error((rocket::http::Status::Unauthorized, ()))
        }
    }
}

/// Check if the given token (in auth header) is valid
#[get("/validate")]
pub fn validate(_token: Token) -> Json<bool> {
    Json(true)
}
