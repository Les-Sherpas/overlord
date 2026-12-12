//! A scripted [`MimicFeed`]: the answer the 429 watch's Mimic read gets, and how often it was asked.

use std::sync::Mutex;

use crate::usage::status::BoxFuture;
use crate::watch429::sources::{FeedError, MimicFeed};
use serde_json::{Map, Value};

#[derive(Debug)]
pub struct Feed {
    answer: Mutex<Result<String, FeedError>>,
    calls: Mutex<usize>,
}

impl Feed {
    pub fn answering(accounts: Value, requests: Value) -> Feed {
        let mut answer = Map::new();
        answer.insert("accounts".to_owned(), accounts);
        answer.insert("requests".to_owned(), requests);
        Feed::with(Ok(Value::Object(answer).to_string()))
    }

    pub fn failing(why: &str) -> Feed {
        Feed::with(Err(FeedError::Failed(why.to_owned())))
    }

    pub fn unconfigured() -> Feed {
        Feed::with(Err(FeedError::NotConfigured))
    }

    pub fn not_serving(why: &str) -> Feed {
        Feed::with(Err(FeedError::NotServed(why.to_owned())))
    }

    fn with(answer: Result<String, FeedError>) -> Feed {
        Feed {
            answer: Mutex::new(answer),
            calls: Mutex::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl MimicFeed for Feed {
    fn read(&self) -> BoxFuture<'_, Result<String, FeedError>> {
        *self.calls.lock().unwrap() += 1;
        let answer = self.answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }
}
