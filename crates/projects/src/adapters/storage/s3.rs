use std::time::Duration;

use async_trait::async_trait;
use propty_core::AppError;
use s3::creds::Credentials;
use s3::error::S3Error;
use s3::region::Region;
use s3::{Bucket, BucketConfiguration};

use super::check_key;
use crate::ports::outbound::StoragePort;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the S3-compatible service is and how to reach it.
#[derive(Clone)]
pub struct S3Settings {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
}

/// Objects in one S3-compatible bucket. Path style is used because the
/// local service has no DNS name per bucket; the bucket is created at
/// startup when it does not exist yet.
pub struct S3 {
    bucket: Box<Bucket>,
}

impl S3 {
    pub async fn connect(settings: S3Settings) -> Result<Self, AppError> {
        let region = Region::Custom {
            region: settings.region,
            endpoint: settings.endpoint,
        };
        let credentials = Credentials::new(
            Some(&settings.access_key),
            Some(&settings.secret_key),
            None,
            None,
            None,
        )
        .map_err(|error| AppError::Internal(anyhow::Error::new(error)))?;

        let bucket = Bucket::new(&settings.bucket, region, credentials)
            .map_err(s3_error)?
            .with_path_style()
            .with_request_timeout(REQUEST_TIMEOUT)
            .map_err(s3_error)?;
        match create_bucket(&bucket).await {
            Ok(()) | Err(S3Error::HttpFailWithBody(409, _)) => {}
            Err(error) => return Err(s3_error(error)),
        }
        Ok(S3 { bucket })
    }
}

// The crate's own create helper adds a location constraint for a custom
// region, which RustFS and more than one S3-compatible service refuse for
// us-east-1; the default configuration sends no constraint.
async fn create_bucket(bucket: &Bucket) -> Result<(), S3Error> {
    use s3::command::Command;
    use s3::request::Request;
    use s3::request::tokio_backend::ReqwestRequest;

    let request = ReqwestRequest::new(
        bucket,
        "",
        Command::CreateBucket {
            config: BucketConfiguration::default(),
        },
    )
    .await?;
    request.response_data(false).await?;
    Ok(())
}

fn s3_error(error: S3Error) -> AppError {
    AppError::Internal(anyhow::Error::new(error))
}

#[async_trait]
impl StoragePort for S3 {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        check_key(key)?;
        self.bucket.put_object(key, bytes).await.map_err(s3_error)?;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        check_key(key)?;
        match self.bucket.get_object(key).await {
            Ok(response) => Ok(Some(response.to_vec())),
            Err(S3Error::HttpFailWithBody(404, _)) => Ok(None),
            Err(error) => Err(s3_error(error)),
        }
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        check_key(key)?;
        match self.bucket.delete_object(key).await {
            Ok(_) | Err(S3Error::HttpFailWithBody(404, _)) => Ok(()),
            Err(error) => Err(s3_error(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_to_an_unreachable_endpoint_is_an_internal_error() {
        let settings = S3Settings {
            endpoint: "http://127.0.0.1:1".into(),
            region: "us-east-1".into(),
            bucket: "propty".into(),
            access_key: "propty".into(),
            secret_key: "propty-dev".into(),
        };
        let error = match S3::connect(settings).await {
            Ok(_) => panic!("nothing listens on port 1"),
            Err(error) => error,
        };
        assert!(matches!(error, AppError::Internal(_)), "{error:?}");
    }
}
