//! The extractors of request input. They are axum's, with every rejection turned into a problem.
//!
//! A rejection's text is never logged nor put in a problem: serde's messages quote the value they
//! refused (`invalid type: string "…"`), which may be a code or a token. The log line names the
//! kind of rejection only.

use axon_core::wire::ErrorCode;
use axon_data::{Pagination, page_bounds};
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Json, Path, Query, Request};
use axum::http::request::Parts;
use serde::de::DeserializeOwned;

use crate::error::ApiError;

/// The page a list returns when the request names none.
const DEFAULT_PAGE: u64 = 1;

/// The size of the page a list returns when the request names none.
const DEFAULT_PAGE_SIZE: u64 = 50;

/// A JSON body. A body that is not JSON is 400 `bad_request`, one of the wrong shape 422
/// `validation_failed`, one without a JSON content type 415 and one over the limit 413.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the handlers that read a body come with Task 7")
)]
pub(crate) struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let kind = match &rejection {
                    JsonRejection::JsonDataError(_) => "json_data",
                    JsonRejection::JsonSyntaxError(_) => "json_syntax",
                    JsonRejection::MissingJsonContentType(_) => "json_content_type",
                    JsonRejection::BytesRejection(_) => "json_body",
                    _ => "json_other",
                };
                tracing::debug!(kind, "refused a request body");
                Err(ApiError::from_status(rejection.status()))
            }
        }
    }
}

/// The path parameters. A value that does not parse is 400 `bad_request`.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the handlers with a path parameter come with Task 6"
    )
)]
pub(crate) struct ApiPath<T>(pub T);

impl<S, T> FromRequestParts<S> for ApiPath<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Send,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<T>::from_request_parts(parts, state).await {
            Ok(Path(value)) => Ok(Self(value)),
            Err(rejection) => {
                let kind = match &rejection {
                    PathRejection::FailedToDeserializePathParams(_) => "path_data",
                    PathRejection::MissingPathParams(_) => "path_missing",
                    _ => "path_other",
                };
                tracing::debug!(kind, "refused a path parameter");
                // A route that names no parameter its handler reads is a fault of ours (500).
                Err(ApiError::from_status(rejection.status()))
            }
        }
    }
}

/// The query string. A value that does not parse is 400 `bad_request`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the handlers with a query come with Task 6")
)]
pub(crate) struct ApiQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(rejection) => {
                let kind = match &rejection {
                    QueryRejection::FailedToDeserializeQueryString(_) => "query_data",
                    _ => "query_other",
                };
                tracing::debug!(kind, "refused a query string");
                Err(ApiError::from_status(rejection.status()))
            }
        }
    }
}

/// The `page` and `page_size` of a list request.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the list handlers come with Task 8")
)]
pub(crate) struct PageParams {
    page: u64,
    page_size: u64,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the list handlers come with Task 8")
)]
impl PageParams {
    /// The page `page` and `page_size` name, with 1 and 50 for what is missing.
    ///
    /// # Errors
    ///
    /// 422 `validation_failed` whenever `axon-data` would refuse the page: `page` 0, `page_size`
    /// outside 1 to 100, or an offset past what the database counts. The services would turn that
    /// refusal into a 500.
    pub(crate) fn from_query(
        page: Option<u64>,
        page_size: Option<u64>,
    ) -> Result<Pagination, ApiError> {
        let params = Self {
            page: page.unwrap_or(DEFAULT_PAGE),
            page_size: page_size.unwrap_or(DEFAULT_PAGE_SIZE),
        };
        let pagination = Pagination {
            page: params.page,
            page_size: params.page_size,
        };
        page_bounds(pagination).map_err(|_| ApiError::new(ErrorCode::ValidationFailed))?;
        Ok(pagination)
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::extract::DefaultBodyLimit;
    use axum::http::{StatusCode, header};
    use axum::routing::{get, post};
    use serde::Deserialize;
    use serde_json::Value;
    use tower::ServiceExt as _;
    use uuid::Uuid;

    use super::*;

    #[derive(Deserialize)]
    struct Named {
        name: String,
    }

    #[derive(Deserialize)]
    struct Limited {
        limit: u32,
    }

    fn app() -> Router {
        Router::new()
            .route(
                "/body",
                post(|ApiJson(named): ApiJson<Named>| async move { named.name }),
            )
            .route(
                "/items/{id}",
                get(|ApiPath(id): ApiPath<Uuid>| async move { id.to_string() }),
            )
            .route(
                "/list",
                get(|ApiQuery(query): ApiQuery<Limited>| async move { query.limit.to_string() }),
            )
            .layer(DefaultBodyLimit::max(32))
    }

    /// The status and the problem (or the body, when it is not JSON) `request` gets.
    async fn answer(request: Request) -> (StatusCode, Value, String) {
        let response = app().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::Null),
            text,
        )
    }

    fn json_post(body: &str) -> Request {
        Request::post("/body")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[tokio::test]
    async fn a_valid_json_body_is_read() {
        let (status, _, text) = answer(json_post(r#"{"name":"axon"}"#)).await;

        assert_eq!((status, text.as_str()), (StatusCode::OK, "axon"));
    }

    #[tokio::test]
    async fn malformed_json_is_400() {
        let (status, problem, _) = answer(json_post(r#"{"name":"#)).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(problem["code"], "bad_request");
    }

    #[tokio::test]
    async fn json_of_the_wrong_shape_is_422() {
        let (status, problem, text) = answer(json_post(r#"{"name":4711}"#)).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(problem["code"], "validation_failed");
        // The refused value is not quoted back.
        assert!(
            !text.contains("4711") && !text.contains("invalid type"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn missing_json_content_type_is_415() {
        let request = Request::post("/body")
            .body(Body::from(r#"{"name":"axon"}"#))
            .unwrap();
        let (status, problem, _) = answer(request).await;

        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(problem["code"], "unsupported_media_type");
    }

    #[tokio::test]
    async fn a_body_over_the_limit_is_413() {
        let (status, problem, _) =
            answer(json_post(&format!(r#"{{"name":"{}"}}"#, "x".repeat(64)))).await;

        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(problem["code"], "payload_too_large");
    }

    #[tokio::test]
    async fn a_bad_path_id_is_400() {
        let ok = Uuid::from_u128(9);
        let (status, _, text) = answer(
            Request::get(format!("/items/{ok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!((status, text), (StatusCode::OK, ok.to_string()));

        let (status, problem, text) = answer(
            Request::get("/items/not-an-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(problem["code"], "bad_request");
        assert!(!text.contains("not-an-id"), "{text}");
    }

    #[tokio::test]
    async fn a_bad_query_is_400() {
        let (status, _, text) =
            answer(Request::get("/list?limit=5").body(Body::empty()).unwrap()).await;
        assert_eq!((status, text.as_str()), (StatusCode::OK, "5"));

        for uri in ["/list?limit=many", "/list"] {
            let (status, problem, text) =
                answer(Request::get(uri).body(Body::empty()).unwrap()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            assert_eq!(problem["code"], "bad_request", "{uri}");
            assert!(!text.contains("many"), "{text}");
        }
    }

    #[test]
    fn page_params_default_and_bound() {
        let page = PageParams::from_query(None, None).unwrap();
        assert_eq!((page.page, page.page_size), (1, 50));
        let page = PageParams::from_query(Some(3), Some(100)).unwrap();
        assert_eq!((page.page, page.page_size), (3, 100));
        let last = i64::MAX.unsigned_abs();
        assert!(PageParams::from_query(Some(last), Some(1)).is_ok());

        for (page, page_size) in [
            (Some(0), None),
            (None, Some(0)),
            (None, Some(101)),
            (None, Some(1000)),
            (Some(u64::MAX), None),
            (Some(last), Some(2)),
            (Some(last + 1), Some(1)),
        ] {
            let error = PageParams::from_query(page, page_size).unwrap_err();
            assert_eq!(
                error.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{page:?} {page_size:?}"
            );
            assert_eq!(error.code(), ErrorCode::ValidationFailed);
        }
    }
}
