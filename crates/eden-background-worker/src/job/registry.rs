use erased_report::ErasedReport;
use serde_json::{Error as DeserializeError, Value};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use crate::{BackgroundJob, job::compute_job_key};

/// Maps each registered job type, keyed by its queue and type, to its type-erased handler.
///
/// Jobs are added through chained [`register`](JobRegistry::register) calls. At runtime, workers
/// look up the handler for each job they claim.
///
/// # Example
///
/// ```rust,no_run
/// use eden_background_worker::JobRegistry;
/// # use eden_background_worker::BackgroundJob;
/// # use erased_report::ErasedReport;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Deserialize, Serialize)]
/// # struct JobA;
/// # impl BackgroundJob for JobA {
/// #     const TYPE: &str = "a";
/// #     type Context = ();
/// #     async fn run(&self, _: ()) -> Result<(), ErasedReport> { Ok(()) }
/// # }
/// # #[derive(Deserialize, Serialize)]
/// # struct JobB;
/// # impl BackgroundJob for JobB {
/// #     const TYPE: &str = "b";
/// #     type Context = ();
/// #     async fn run(&self, _: ()) -> Result<(), ErasedReport> { Ok(()) }
/// # }
///
/// let registry = JobRegistry::new()
///     .register::<JobA>()
///     .register::<JobB>();
/// ```
#[must_use]
#[derive(Clone)]
pub struct JobRegistry<C> {
    descriptors: HashMap<String, JobDescriptor<C>>,
}

impl<C> JobRegistry<C>
where
    C: Clone + Send + Sync + 'static,
{
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self {
            descriptors: HashMap::new(),
        }
    }

    /// Registers a [`BackgroundJob`] type so workers can deserialize and run it.
    ///
    /// # Panics
    ///
    /// Panics if the same queue and job type were already registered, or if
    /// either is not a valid job name.
    pub fn register<J>(mut self) -> Self
    where
        J: BackgroundJob<Context = C>,
    {
        let key = compute_job_key(J::QUEUE, J::TYPE);
        let previous = self
            .descriptors
            .insert(key.clone(), JobDescriptor::of::<J>());

        assert!(
            previous.is_none(),
            "background job {key:?} is already registered"
        );

        self
    }

    /// Checks whether a handler for job type `J` has been registered.
    ///
    /// # Panics
    ///
    /// Panics if either `J::TYPE` or `J::QUEUE` does not follow its
    /// naming conventions.
    #[must_use]
    pub fn contains<J: BackgroundJob<Context = C>>(&self) -> bool {
        self.descriptors
            .contains_key(&compute_job_key(J::QUEUE, J::TYPE))
    }

    /// Lists the key of every registered job type, in the form `<queue>.<job_type>`.
    pub fn types(&self) -> impl Iterator<Item = &str> + '_ {
        self.descriptors.keys().map(String::as_str)
    }

    /// Returns the keys of the registered job types that belong to one
    /// of `queues`, or all keys when `queues` is `None`.
    pub(crate) fn keys(&self, queues: Option<&[String]>) -> Vec<String> {
        let mut keys = self
            .descriptors
            .keys()
            .filter(|key| {
                let (queue, _) = key.split_once('.').expect(
                    "registered keys should contain a queue and a type separated by one period",
                );

                queues.is_none_or(|queues| queues.iter().any(|selected| selected == queue))
            })
            .cloned()
            .collect::<Vec<_>>();

        keys.sort();
        keys
    }

    /// Returns the longest timeout among the job types in `keys`.
    ///
    /// Keys that are not registered are ignored. Returns zero if
    /// none of them is registered.
    pub(crate) fn max_timeout(&self, keys: &[String]) -> Duration {
        keys.iter()
            .filter_map(|key| self.descriptors.get(key))
            .map(|descriptor| descriptor.timeout)
            .max()
            .unwrap_or_default()
    }

    /// Retrieves the [`JobDescriptor`] for a key in the form
    /// `<queue>.<job_type>`, if registered.
    #[must_use]
    pub(crate) fn get(&self, job_key: &str) -> Option<&JobDescriptor<C>> {
        self.descriptors.get(job_key)
    }
}

impl<C> Default for JobRegistry<C>
where
    C: Clone + Send + Sync + 'static,
{
    /// Creates a new empty [`JobRegistry`].
    fn default() -> Self {
        Self::new()
    }
}

/// Holds the execution closure and configuration for a single
/// registered job type.
#[derive(Clone)]
pub(crate) struct JobDescriptor<C> {
    decode: Arc<DecodeFn<C>>,

    pub max_retries: Option<u16>,
    pub retry_delay: Duration,
    pub timeout: Duration,
}

impl<C> JobDescriptor<C>
where
    C: Clone + Send + Sync + 'static,
{
    fn of<J>() -> Self
    where
        J: BackgroundJob<Context = C>,
    {
        let decode: Arc<DecodeFn<C>> = Arc::new(|context, payload| {
            let job: J = serde_json::from_value(payload)?;
            Ok(Box::pin(async move { job.run(context).await }))
        });

        Self {
            decode,
            max_retries: J::MAX_RETRIES,
            retry_delay: J::RETRY_DELAY,
            timeout: J::TIMEOUT,
        }
    }

    /// Deserializes `payload` into the job and returns a future
    /// that runs it with `context`.
    ///
    /// Returns an error if `payload` does not match the job's type.
    pub fn decode(&self, context: C, payload: Value) -> Result<JobFuture, DeserializeError> {
        (self.decode)(context, payload)
    }
}

pub(crate) type JobFuture = Pin<Box<dyn Future<Output = Result<(), ErasedReport>> + Send>>;

type DecodeFn<C> = dyn Fn(C, Value) -> Result<JobFuture, DeserializeError> + Send + Sync;

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Deserialize, Serialize)]
    struct Add(usize);

    impl BackgroundJob for Add {
        const TYPE: &str = "add";
        type Context = Arc<AtomicUsize>;

        async fn run(&self, context: Self::Context) -> Result<(), ErasedReport> {
            context.fetch_add(self.0, Ordering::Relaxed);
            Ok(())
        }
    }

    #[tokio::test]
    async fn decodes_and_runs_registered_job() {
        let context = Arc::new(AtomicUsize::new(0));
        let registry = JobRegistry::new().register::<Add>();
        let descriptor = registry.get("default.add").unwrap();
        let payload = serde_json::to_value(Add(3)).unwrap();

        descriptor
            .decode(context.clone(), payload)
            .unwrap()
            .await
            .unwrap();

        assert_eq!(context.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn rejects_invalid_payload() {
        let context = Arc::new(AtomicUsize::new(0));
        let registry = JobRegistry::new().register::<Add>();
        let descriptor = registry.get("default.add").unwrap();

        let result = descriptor.decode(context, Value::Null);
        assert!(result.is_err());
    }

    #[test]
    #[should_panic(expected = "background job \"default.add\" is already registered")]
    fn rejects_duplicate_job_type() {
        _ = JobRegistry::new().register::<Add>().register::<Add>();
    }

    #[derive(Deserialize, Serialize)]
    struct TestAdd(usize);

    impl BackgroundJob for TestAdd {
        const TYPE: &str = "add";
        const QUEUE: &str = "test";
        type Context = Arc<AtomicUsize>;

        async fn run(&self, context: Self::Context) -> Result<(), ErasedReport> {
            context.fetch_add(self.0, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn permits_the_same_type_in_different_queues() {
        let registry = JobRegistry::new().register::<Add>().register::<TestAdd>();
        assert!(registry.contains::<Add>());
        assert!(registry.contains::<TestAdd>());
        assert!(registry.get("default.add").is_some());
        assert!(registry.get("test.add").is_some());
    }
}
