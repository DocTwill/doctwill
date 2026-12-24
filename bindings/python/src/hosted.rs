//! The agent for hosted models as Python sees it. Python gives the settings and, where there are any, a function that
//! fetches a key, a chat model of the caller's own and a function that wants to hear what goes out. All the rest
//! happens without the lock of the interpreter.
use crate::{Agent, exception, interrupt, view};
use doctwill::{
    Answer, Error, PictureRequest, Recognizer,
    hosted::{Complaint, Failure, FailureKind, HostedOcr, Names, Own, Said, Sending, Token},
};
use pyo3::{
    exceptions::PyException,
    prelude::*,
    pybacked::PyBackedBytes,
    types::{PyBytes, PyDict, PyList},
};
use serde_json::{Map, Value};
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

/// The agent in Rust behind doctwill.OCRAgent.
#[pyclass(name = "_HostedOCR", module = "doctwill._native", frozen)]
pub(crate) struct Hosted {
    agent: Arc<HostedOcr>,
    /// Whether the caller has given a chat model. It is called on the thread that asks.
    chat: bool,
}

/// The agent of an OCRAgent whose methods nobody has replaced: the loader asks it without a way through Python.
pub(crate) struct Direct {
    reader: Py<PyAny>,
    agent: Arc<HostedOcr>,
}

fn engine(py: Python<'_>, reader: &Py<PyAny>) -> Option<Arc<HostedOcr>> {
    let engine = reader.getattr(py, "_engine").ok()?;
    let engine = engine.bind(py).cast::<Hosted>().ok()?.get();
    (!engine.chat).then(|| engine.agent.clone())
}

impl Direct {
    pub fn of(py: Python<'_>, reader: &Py<PyAny>) -> Option<Self> {
        let agent = engine(py, reader)?;
        Some(Self {
            reader: reader.clone_ref(py),
            agent,
        })
    }

    /// The way through Python, when somebody has put a method of his own into the class or the object after the loader
    /// was made, as tests do.
    fn replaced(&self) -> Option<Agent> {
        Python::attach(|py| match engine(py, &self.reader) {
            Some(agent) if Arc::ptr_eq(&agent, &self.agent) => None,
            _ => Some(Agent::new(py, self.reader.clone_ref(py))),
        })
    }
}

impl Recognizer for Direct {
    fn identity(&self) -> Option<String> {
        self.agent.identity()
    }
    fn profile(&self) -> &str {
        self.agent.profile()
    }
    fn reader(&self) -> (String, String) {
        self.agent.reader()
    }
    fn at_once(&self) -> usize {
        self.agent.at_once()
    }
    fn before_sending(
        &self,
        file: &str,
        pictures: &[PictureRequest],
        again: bool,
    ) -> doctwill::Result<()> {
        self.agent.before_sending(file, pictures, again)
    }
    fn recognize(&self, picture: &[u8], neighbors: &[Vec<u8>]) -> doctwill::Result<Answer> {
        match self.replaced() {
            Some(agent) => agent.recognize(picture, neighbors),
            None => self.agent.recognize(picture, neighbors),
        }
    }
    fn recognize_many(&self, pictures: &[PictureRequest]) -> Vec<Option<doctwill::Result<Answer>>> {
        match self.replaced() {
            Some(agent) => agent.recognize_many(pictures),
            None => self.agent.recognize_many(pictures),
        }
    }
}

/// An exception of Python that ends a read, and a batch with all its files.
fn stop(error: PyErr) -> Error {
    doctwill::stop_batch(interrupt(error))
}

fn kind_of(error: &PyErr, py: Python<'_>) -> String {
    let name = error.value(py).get_type().name();
    name.map_or_else(|_| "an error".into(), |name| name.to_string())
}

/// What an exception out of the caller's own code means for the read. `what` has raised it.
fn failure(py: Python<'_>, error: PyErr, what: &str, setting: bool) -> Failure {
    if !error.is_instance_of::<PyException>(py) {
        let Error::Io(cause) = stop(error) else {
            unreachable!("an interruption")
        };
        return Failure {
            kind: FailureKind::Ended,
            sentence: "the read has ended".into(),
            status: None,
            setting: false,
            cause: cause.into_inner(),
        };
    }
    let value = error.value(py);
    let own = value
        .getattr("setting")
        .and_then(|setting| setting.is_truthy())
        .unwrap_or(false);
    let sentence = match own {
        true => value.to_string(),
        // Its words can hold details of a request.
        false => format!("{what} raised {}", kind_of(&error, py)),
    };
    Failure {
        kind: FailureKind::Model,
        sentence,
        status: None,
        setting: own || setting,
        cause: Some(Box::new(error)),
    }
}

/// The exception for a failure: the caller's own one, or one of doctwill.ocr.errors.
fn raised(py: Python<'_>, failure: Failure) -> PyErr {
    let Failure {
        kind,
        sentence,
        status,
        setting,
        cause,
    } = failure;
    if let Some(Ok(error)) = cause.map(|cause| cause.downcast::<PyErr>()) {
        return *error;
    }
    if kind == FailureKind::Ended {
        return exception(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
    }
    let made = || {
        let errors = py.import("doctwill.ocr.errors")?;
        errors.call_method1("made", (format!("{kind:?}"), sentence, status, setting))
    };
    match made() {
        Ok(error) => PyErr::from_value(error),
        Err(error) => error,
    }
}

/// An answer as recognize() returns it: only what the model has said stands there.
fn told(py: Python<'_>, answer: Answer) -> PyResult<Bound<'_, PyDict>> {
    let told = PyDict::new(py);
    told.set_item("text", answer.text)?;
    told.set_item("refused", answer.refused)?;
    for (name, said) in [("kind", answer.kind), ("legibility", answer.legibility)] {
        if let Some(said) = said {
            told.set_item(name, said)?;
        }
    }
    let lists = [
        (
            "unsure",
            view(py, &answer.unsure)?,
            answer.unsure.is_empty(),
        ),
        (
            "values",
            view(py, &answer.values)?,
            answer.values.is_empty(),
        ),
        ("links", view(py, &answer.links)?, answer.links.is_empty()),
        ("boxes", view(py, &answer.boxes)?, answer.boxes.is_empty()),
    ];
    for (name, list, _) in lists.into_iter().filter(|(_, _, empty)| !empty) {
        told.set_item(name, list)?;
    }
    for (name, on) in [("empty", answer.empty), ("cut", answer.cut)] {
        if on {
            told.set_item(name, true)?;
        }
    }
    told.set_item("input_tokens", answer.input_tokens)?;
    told.set_item("output_tokens", answer.output_tokens)?;
    Ok(told)
}

/// The settings as JSON. The package has turned objects of Python into plain values before.
pub(crate) fn settings(given: &Bound<'_, PyDict>) -> PyResult<Map<String, Value>> {
    pythonize::depythonize(given).map_err(PyErr::from)
}

/// A key out of a function in Python. `start` begins to ask in a thread of Python and gives the queue for the result, so
/// that nobody has to wait for it when the read has ended.
fn tokens(start: Py<PyAny>) -> impl Fn(&dyn Fn() -> bool) -> Result<Token, Failure> + Send + Sync {
    const WHAT: &str = "the function that gives the key";
    let token = |given: Bound<'_, PyAny>| -> PyResult<Token> {
        let (value, until, project, payer): (String, Option<f64>, _, _) = given.extract()?;
        let until = until.and_then(|until| Duration::try_from_secs_f64(until).ok());
        Ok(Token {
            value,
            until: until.map(|until| SystemTime::UNIX_EPOCH + until),
            project,
            payer,
        })
    };
    move |ended| {
        let back = Python::attach(|py| {
            let back = start.call0(py);
            back.map_err(|error| failure(py, error, WHAT, true))
        })?;
        while !ended() {
            let found = Python::attach(|py| {
                let got = || -> PyResult<Option<Token>> {
                    // The lock of the interpreter is free while it waits.
                    let got = back.bind(py).call_method1("get", (true, 0.05));
                    let empty = py.import("queue")?.getattr("Empty")?;
                    let got = match got {
                        Err(error) if error.is_instance(py, &empty) => return Ok(None),
                        got => got?,
                    };
                    let (given, error): (Bound<'_, PyAny>, Bound<'_, PyAny>) = got.extract()?;
                    match error.is_none() {
                        true => token(given).map(Some),
                        false => Err(PyErr::from_value(error)),
                    }
                };
                got().map_err(|error| failure(py, error, WHAT, true))
            })?;
            if let Some(found) = found {
                return Ok(found);
            }
        }
        Err(over())
    }
}

/// The end of a read that somebody else has told already.
fn over() -> Failure {
    Failure {
        kind: FailureKind::Ended,
        sentence: "the read has ended".into(),
        status: None,
        setting: false,
        cause: None,
    }
}

/// The chat model of a caller, through OCRAgent._asked, which gives back a tuple of what [`Said`] holds.
fn chat(ask: Py<PyAny>) -> impl Fn(&PictureRequest, bool) -> Result<Said, Complaint> + Send + Sync {
    let ended = || Complaint {
        status: None,
        text: String::new(),
        headers: Vec::new(),
        failure: over(),
    };
    move |shown, formed| {
        // Another reader can have stopped the batch while this one waited for its turn.
        doctwill::before_ocr().map_err(|_| ended())?;
        Python::attach(|py| {
            doctwill::start_ocr().map_err(|_| ended())?;
            let said = || -> PyResult<Said> {
                py.check_signals()?;
                let beside = PyList::new(
                    py,
                    shown.neighbors.iter().map(|page| PyBytes::new(py, page)),
                )?;
                let picture = PyBytes::new(py, shown.picture);
                let said = ask.bind(py).call1((picture, beside, formed))?;
                let (text, refused, cut, input_tokens, output_tokens) = said.extract()?;
                Ok(Said {
                    text,
                    refused,
                    cut,
                    input_tokens,
                    output_tokens,
                })
            };
            said().map_err(|error| {
                type Seen = (Option<u16>, String, Vec<(String, String)>);
                let seen = || -> PyResult<Seen> {
                    let errors = py.import("doctwill.ocr.errors")?;
                    errors.call_method1("seen", (error.value(py),))?.extract()
                };
                let (status, text, headers) = match error.is_instance_of::<PyException>(py) {
                    true => seen().unwrap_or_default(),
                    false => Default::default(),
                };
                Complaint {
                    status,
                    text,
                    headers,
                    failure: failure(py, error, "the OCR provider", false),
                }
            })
        })
    }
}

/// Tells a function of the caller what is about to leave.
fn before(tell: Py<PyAny>) -> impl Fn(Sending) -> doctwill::Result<()> + Send + Sync {
    move |sending| {
        Python::attach(|py| {
            let tell = || -> PyResult<()> {
                let told = PyDict::new(py);
                told.set_item("file", sending.file)?;
                told.set_item("pictures", sending.pictures)?;
                told.set_item("beside", sending.beside)?;
                told.set_item("again", sending.again)?;
                told.set_item("provider", sending.provider)?;
                told.set_item("host", sending.host)?;
                told.set_item("model", sending.model)?;
                tell.bind(py).call1((told,)).map(|_| ())
            };
            tell().map_err(stop)
        })
    }
}

#[pymethods]
impl Hosted {
    #[new]
    #[pyo3(signature = (provider, model, settings, *, tokens=None, google=false, chat=None, before_send=None, proxy=None, names="python"))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        provider: &str,
        model: Option<&str>,
        settings: &Bound<'_, PyDict>,
        tokens: Option<Py<PyAny>>,
        google: bool,
        chat: Option<Py<PyAny>>,
        before_send: Option<Py<PyAny>>,
        proxy: Option<String>,
        names: &str,
    ) -> PyResult<Self> {
        let given = chat.is_some();
        let own = Own {
            tokens: tokens.map(|ask| Arc::new(self::tokens(ask)) as _),
            google,
            chat: chat.map(|ask| Arc::new(self::chat(ask)) as _),
            // Python runs the handlers of signals only when its main thread looks.
            watch: Some(Arc::new(|| {
                Python::try_attach(|py| py.check_signals().map_err(stop))
                    .unwrap_or_else(|| Err(Error::Io(std::io::ErrorKind::Interrupted.into())))
            })),
            before_send: before_send.map(|tell| Arc::new(before(tell)) as _),
            proxy,
            names: if names == "command" {
                Names::Command
            } else {
                Names::Python
            },
        };
        let agent = HostedOcr::with(provider, model, self::settings(settings)?, own);
        Ok(Self {
            agent: Arc::new(agent.map_err(exception)?),
            chat: given,
        })
    }

    #[getter]
    fn identity(&self) -> Option<String> {
        self.agent.identity()
    }

    #[getter]
    fn host(&self) -> String {
        self.agent.host()
    }

    #[getter]
    fn model(&self) -> &str {
        self.agent.model()
    }

    #[getter]
    fn notes(&self) -> Vec<String> {
        self.agent.notes().to_vec()
    }

    #[getter]
    fn max_concurrency(&self) -> usize {
        self.agent.at_once()
    }

    fn instructions(&self, formed: bool) -> &str {
        self.agent.instructions(formed).0
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.agent)
    }

    fn recognize<'py>(
        &self,
        py: Python<'py>,
        picture: PyBackedBytes,
        neighbors: Vec<PyBackedBytes>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let beside: Vec<Vec<u8>> = neighbors.iter().map(|page| page.to_vec()).collect();
        let shown = PictureRequest {
            picture: &picture,
            neighbors: &beside,
        };
        let answer = crate::stream::detach(py, || match self.chat {
            true => Ok(self.agent.read_here(&shown)),
            false => {
                let mut answers = self.agent.read(&[shown])?;
                Ok(answers
                    .pop()
                    .flatten()
                    .expect("an answer for the only picture"))
            }
        })?;
        match answer.map_err(exception)? {
            Ok(answer) => told(py, answer),
            Err(failure) => Err(raised(py, failure)),
        }
    }

    /// One entry for each picture: the answer, the exception, or None for one that was not asked for.
    fn recognize_many<'py>(
        &self,
        py: Python<'py>,
        pictures: Vec<PyBackedBytes>,
        neighbors: Vec<Vec<PyBackedBytes>>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        let beside: Vec<Vec<Vec<u8>>> = (neighbors.iter())
            .map(|pages| pages.iter().map(|page| page.to_vec()).collect())
            .collect();
        let shown: Vec<PictureRequest> = (pictures.iter().enumerate())
            .map(|(n, picture)| PictureRequest {
                picture,
                neighbors: beside.get(n).map_or(&[], Vec::as_slice),
            })
            .collect();
        let answers = crate::stream::detach(py, || self.agent.read(&shown))?.map_err(exception)?;
        let entry = |answer: Option<Result<Answer, Failure>>| match answer {
            None => Ok(py.None()),
            Some(Ok(answer)) => Ok(told(py, answer)?.into_any().unbind()),
            Some(Err(failure)) => Ok(raised(py, failure).into_value(py).into_any()),
        };
        answers.into_iter().map(entry).collect()
    }
}

/// The settings of a provider as they are checked before anything is sent.
#[pyfunction]
#[pyo3(signature = (provider, model, given, credentials=false))]
pub(crate) fn _ocr_settings(
    py: Python<'_>,
    provider: &str,
    model: &str,
    given: &Bound<'_, PyDict>,
    credentials: bool,
) -> PyResult<Py<PyAny>> {
    let checked = doctwill::hosted::normalized(provider, model, settings(given)?, credentials);
    view(py, &checked.map_err(exception)?)
}

/// What to use instead of a setting that only LangChain and its clients had.
#[pyfunction]
pub(crate) fn _ocr_instead(name: &str) -> Option<&'static str> {
    doctwill::hosted::instead(name)
}

/// The name of a provider, its default model with the page that recommends it, and the variables of its key.
type Known = (String, Option<(String, String)>, Vec<String>);

/// Every provider.
#[pyfunction]
pub(crate) fn _ocr_providers() -> Vec<Known> {
    let own = |text: &str| text.to_owned();
    (doctwill::hosted::Provider::ALL.into_iter())
        .map(|provider| {
            let model = provider
                .model()
                .map(|(model, page)| (own(model), own(page)));
            (
                own(provider.name()),
                model,
                provider.keys().iter().map(|key| own(key)).collect(),
            )
        })
        .collect()
}

/// The address that the requests of a provider go to when the caller gives none.
#[pyfunction]
pub(crate) fn _ocr_address(provider: &str, location: Option<&str>) -> PyResult<String> {
    let found = doctwill::hosted::Provider::find(provider);
    let found =
        found.ok_or_else(|| pyo3::exceptions::PyValueError::new_err("Unknown OCR provider"))?;
    Ok(doctwill::hosted::usual_address(found, location))
}

/// Whether a server at this address can be asked without a key.
#[pyfunction]
pub(crate) fn _ocr_is_near(url: &str) -> bool {
    doctwill::hosted::is_near(url)
}
