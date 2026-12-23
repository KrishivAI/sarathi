// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Audio in OpenAI's format: `POST /v1/audio/transcriptions` and
//! `/v1/audio/translations` (a multipart upload), and `/v1/audio/speech`
//! (JSON in, audio out).
//!
//! OpenAI's API, compatible ones and Azure have these calls; the other
//! providers are refused. Only documented fields are passed on, any other
//! field is refused.

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::error::TranslateError;
use super::ingress::{MAX_REQUEST_BYTES, invalid, json_error, reject_unknown, unsupported_field};
use super::provider::{HttpRequest, ProviderKind, Target, openai_post, provider_error, saturate};

/// `OpenAI`'s limit on the `input` of speech, in characters.
pub const MAX_SPEECH_CHARS: usize = 4096;

/// The audio formats speech can be asked for in.
const SPEECH_FORMATS: [&str; 6] = ["mp3", "opus", "aac", "flac", "wav", "pcm"];

impl ProviderKind {
    /// Whether the provider has audio calls that are known here.
    #[must_use]
    pub fn supports_audio(self) -> bool {
        matches!(self, ProviderKind::OpenAi | ProviderKind::Azure)
    }
}

fn not_supported(kind: ProviderKind) -> TranslateError {
    TranslateError::Unsupported(format!("{} targets have no audio", kind.as_str()))
}

/// Whether the target's model, or the deployment that serves it, has a name
/// that starts with `prefix`.
fn is_model(target: &Target, prefix: &str) -> bool {
    [Some(target.model.as_str()), target.deployment.as_deref()]
        .into_iter()
        .flatten()
        .any(|name| name.starts_with(prefix))
}

// ---------------------------------------------------------------------
// Transcription and translation
// ---------------------------------------------------------------------

/// What is done with the speech of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Task {
    /// Written down in the language that is spoken.
    Transcription,
    /// Written down in English.
    Translation,
}

impl Task {
    fn path(self) -> &'static str {
        match self {
            Task::Transcription => "audio/transcriptions",
            Task::Translation => "audio/translations",
        }
    }
}

/// The form of a transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextFormat {
    /// An object with the text.
    Json,
    /// The text alone.
    Text,
    /// An object with the text, its segments and their times.
    VerboseJson,
    /// `SubRip` subtitles.
    Srt,
    /// `WebVTT` subtitles.
    Vtt,
}

impl TextFormat {
    /// The name in a request.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TextFormat::Json => "json",
            TextFormat::Text => "text",
            TextFormat::VerboseJson => "verbose_json",
            TextFormat::Srt => "srt",
            TextFormat::Vtt => "vtt",
        }
    }

    /// The content type of a transcript in this format.
    #[must_use]
    pub fn content_type(self) -> &'static str {
        match self {
            TextFormat::Json | TextFormat::VerboseJson => "application/json",
            TextFormat::Text => "text/plain; charset=utf-8",
            TextFormat::Srt => "application/x-subrip; charset=utf-8",
            TextFormat::Vtt => "text/vtt; charset=utf-8",
        }
    }
}

/// The file of an upload. Its `Debug` text shows the length of the content,
/// not the content.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AudioFile {
    /// The file's name. Providers read the audio format from its ending.
    pub name: String,
    /// The content type; `application/octet-stream` is sent when it is empty.
    pub content_type: String,
    /// The content.
    pub bytes: Vec<u8>,
}

impl AudioFile {
    /// A file with this name, content type and content.
    #[must_use]
    pub fn new(name: impl Into<String>, content_type: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            content_type: content_type.into(),
            bytes,
        }
    }
}

impl fmt::Debug for AudioFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioFile")
            .field("name", &self.name)
            .field("content_type", &self.content_type)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// A request to write down the speech of a file.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TranscribeRequest {
    /// Transcription or translation.
    pub task: Task,
    /// The model the caller asked for.
    pub model: String,
    /// The language that is spoken (`en`); transcription only.
    pub language: Option<String>,
    /// Text that guides the style, or the words before the file's.
    pub prompt: Option<String>,
    /// The form of the answer.
    pub response_format: TextFormat,
    /// From 0 to 1.
    pub temperature: Option<f64>,
    /// `word` and/or `segment`; transcription only, needs
    /// [`TextFormat::VerboseJson`].
    pub timestamp_granularities: Vec<String>,
    /// The audio.
    pub file: AudioFile,
}

impl TranscribeRequest {
    /// A request for a JSON answer with nothing else set.
    #[must_use]
    pub fn new(task: Task, model: impl Into<String>, file: AudioFile) -> Self {
        Self {
            task,
            model: model.into(),
            language: None,
            prompt: None,
            response_format: TextFormat::Json,
            temperature: None,
            timestamp_granularities: Vec::new(),
            file,
        }
    }

    fn check(&self) -> Result<(), TranslateError> {
        if self.model.is_empty() {
            return Err(invalid("model is required"));
        }
        if self.task == Task::Translation {
            if self.language.is_some() {
                return Err(unsupported_field("language"));
            }
            if !self.timestamp_granularities.is_empty() {
                return Err(unsupported_field("timestamp_granularities"));
            }
        }
        if self.temperature.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
            return Err(invalid("temperature must be a number from 0 to 1"));
        }
        let known = |g: &String| ["word", "segment"].contains(&g.as_str());
        if !self.timestamp_granularities.iter().all(known) {
            return Err(invalid(
                "timestamp_granularities must be one of word, segment",
            ));
        }
        if !self.timestamp_granularities.is_empty()
            && self.response_format != TextFormat::VerboseJson
        {
            return Err(invalid(
                "timestamp_granularities needs response_format verbose_json",
            ));
        }
        self.file.check()
    }
}

impl AudioFile {
    /// Name and content type go into the headers of a part, so neither may
    /// end a line.
    fn check(&self) -> Result<(), TranslateError> {
        if self.bytes.is_empty() {
            return Err(invalid("file is required and must not be empty"));
        }
        if self.bytes.len() > MAX_REQUEST_BYTES {
            return Err(invalid(&format!(
                "the file is larger than {MAX_REQUEST_BYTES} bytes"
            )));
        }
        if self.name.is_empty() || self.name.chars().any(char::is_control) {
            return Err(invalid("the file needs a name without control characters"));
        }
        if !self.content_type.bytes().all(|b| matches!(b, b' '..=b'~')) {
            return Err(invalid("the file's content type is not valid"));
        }
        Ok(())
    }
}

/// Reads the form of a transcription or a translation: its text fields in
/// their order, and the file. The caller takes the multipart body apart.
///
/// # Errors
/// `InvalidRequest` for a form that is too large, for a field that is missing,
/// given twice or out of range and for an empty file; `Unsupported` for
/// `stream: true` and for fields that are not known here.
pub fn parse_transcription(
    task: Task,
    fields: &[(String, String)],
    file: AudioFile,
) -> Result<TranscribeRequest, TranslateError> {
    let size = fields
        .iter()
        .fold(file.bytes.len(), |n, (k, v)| n + k.len() + v.len());
    if size > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the form is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    let mut model = None;
    let mut language = None;
    let mut prompt = None;
    let mut format = None;
    let mut temperature = None;
    let mut granularities: Vec<String> = Vec::new();
    for (name, value) in fields {
        let slot = match name.as_str() {
            "model" => &mut model,
            "language" if task == Task::Transcription => &mut language,
            "prompt" => &mut prompt,
            "response_format" => &mut format,
            "temperature" => &mut temperature,
            "timestamp_granularities" | "timestamp_granularities[]"
                if task == Task::Transcription =>
            {
                // The values are checked with the request.
                if !granularities.contains(value) && granularities.len() < 3 {
                    granularities.push(value.clone());
                }
                continue;
            }
            // `stream: false` asks for what is done anyway.
            "stream" if value == "false" => continue,
            other => return Err(unsupported_field(other)),
        };
        if slot.replace(value.as_str()).is_some() {
            return Err(invalid(&format!("field '{name}' is given twice")));
        }
    }
    let response_format = match format {
        None | Some("json") => TextFormat::Json,
        Some("text") => TextFormat::Text,
        Some("verbose_json") => TextFormat::VerboseJson,
        Some("srt") => TextFormat::Srt,
        Some("vtt") => TextFormat::Vtt,
        Some(_) => {
            return Err(invalid(
                "response_format must be one of json, text, verbose_json, srt, vtt",
            ));
        }
    };
    let temperature = temperature
        .map(|t| t.trim().parse::<f64>())
        .transpose()
        .map_err(|_| invalid("temperature must be a number from 0 to 1"))?;
    let set = |value: Option<&str>| value.filter(|v| !v.is_empty()).map(str::to_owned);
    let request = TranscribeRequest {
        task,
        model: model.unwrap_or_default().to_owned(),
        language: set(language),
        prompt: set(prompt),
        response_format,
        temperature,
        timestamp_granularities: granularities,
        file,
    };
    request.check()?;
    Ok(request)
}

/// The request for the target, with the file in its multipart body.
///
/// # Errors
/// `Unsupported` for a provider without audio; `InvalidRequest` for a value
/// out of range, for a format the model does not answer in, and for an Azure
/// target without a deployment or a version.
pub fn build_transcription(
    target: &Target,
    req: &TranscribeRequest,
) -> Result<HttpRequest, TranslateError> {
    let Some(http) = openai_post(target, req.task.path()) else {
        return Err(not_supported(target.kind));
    };
    let mut http = http?;
    req.check()?;
    // The gpt-4o models answer in json or text only: said before a request
    // is sent.
    if is_model(target, "gpt-4o")
        && !matches!(req.response_format, TextFormat::Json | TextFormat::Text)
    {
        return Err(invalid(
            "this model supports only the json and text response formats",
        ));
    }
    let temperature = req.temperature.map(|t| t.to_string());
    let mut fields: Vec<(&str, &str)> = Vec::new();
    // Azure names the model in the address.
    if target.kind == ProviderKind::OpenAi {
        fields.push(("model", &target.model));
    }
    fields.push(("response_format", req.response_format.as_str()));
    let optional = [
        ("language", &req.language),
        ("prompt", &req.prompt),
        ("temperature", &temperature),
    ];
    for (name, value) in optional {
        fields.extend(value.as_deref().map(|v| (name, v)));
    }
    for granularity in &req.timestamp_granularities {
        fields.push(("timestamp_granularities[]", granularity));
    }
    let (content_type, body) = multipart(&fields, &req.file);
    http.headers
        .retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    http.headers.push(("content-type".into(), content_type));
    http.body = body;
    Ok(http)
}

/// The start of every boundary; a number of eight hex digits follows.
const BOUNDARY: &str = "sarathi-form-data-";

/// A boundary that is in none of `contents`: the first number that does not
/// follow [`BOUNDARY`] anywhere in them. One pass, whatever they hold.
fn boundary(contents: &[&[u8]]) -> String {
    let mut used = BTreeSet::new();
    for content in contents {
        for window in content.windows(BOUNDARY.len() + 8) {
            let number = window
                .strip_prefix(BOUNDARY.as_bytes())
                .and_then(|digits| std::str::from_utf8(digits).ok())
                .and_then(|digits| u32::from_str_radix(digits, 16).ok());
            used.extend(number);
        }
    }
    // Contents of a few MiB cannot hold every number.
    let free = (0..=u32::MAX).find(|n| !used.contains(n)).unwrap_or(0);
    format!("{BOUNDARY}{free:08x}")
}

/// A `multipart/form-data` body of text fields and one file, with its
/// content type. The field names are this module's own.
fn multipart(fields: &[(&str, &str)], file: &AudioFile) -> (String, Vec<u8>) {
    let mut contents: Vec<&[u8]> = fields.iter().map(|(_, v)| v.as_bytes()).collect();
    contents.extend([
        file.name.as_bytes(),
        file.content_type.as_bytes(),
        &file.bytes,
    ]);
    let boundary = boundary(&contents);
    let mut body = Vec::with_capacity(file.bytes.len() + 1024);
    for (name, value) in fields {
        let head = format!(
            "--{boundary}\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        );
        body.extend_from_slice(head.as_bytes());
    }
    // A quote is written as browsers write it; `check` refused line breaks.
    let name = file.name.replace('"', "%22");
    let content_type = match file.content_type.trim() {
        "" => "application/octet-stream",
        given => given,
    };
    let head = format!(
        "--{boundary}\r\ncontent-disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
         content-type: {content_type}\r\n\r\n"
    );
    body.extend_from_slice(head.as_bytes());
    body.extend_from_slice(&file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// A piece of a subtitle file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Piece {
    /// Lines that are kept as they came: numbers, times, headers and blank
    /// lines.
    Kept(String),
    /// The spoken text of one cue. Its lines are one text, since a phrase may
    /// run over a line break.
    Cue {
        /// The spoken lines, joined with `\n`.
        text: String,
        /// The line break after each line, as it came.
        breaks: Vec<String>,
    },
}

/// The answer to a transcription or a translation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Transcript {
    /// `json` or `verbose_json`, cut to the documented fields.
    Json(Map<String, Value>, TextFormat),
    /// `text`: the whole answer is text.
    Text(String),
    /// `srt` or `vtt`.
    Subtitles(Vec<Piece>, TextFormat),
}

/// What the provider counted; what it did not report is `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct AudioUsage {
    /// Tokens of the audio and the prompt.
    pub input_tokens: Option<u32>,
    /// Tokens of the transcript.
    pub output_tokens: Option<u32>,
    /// Seconds of audio, from models that are billed by time.
    pub seconds: Option<f64>,
}

/// A transcript with its counts.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TranscriptAnswer {
    /// The transcript.
    pub transcript: Transcript,
    /// The provider's counts; `None` when it reports none.
    pub usage: Option<AudioUsage>,
}

impl Transcript {
    /// The content type of [`render`](Self::render)'s bytes.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        match self {
            Transcript::Json(_, f) | Transcript::Subtitles(_, f) => f.content_type(),
            Transcript::Text(_) => TextFormat::Text.content_type(),
        }
    }

    /// Every piece of spoken text in the answer, to be read or rewritten.
    /// Never a number, a time or a field name.
    pub fn slots(&mut self) -> Vec<&mut String> {
        match self {
            Transcript::Text(t) => vec![t],
            Transcript::Subtitles(pieces, _) => pieces
                .iter_mut()
                .filter_map(|p| match p {
                    Piece::Cue { text, .. } => Some(text),
                    Piece::Kept(_) => None,
                })
                .collect(),
            Transcript::Json(map, _) => {
                let mut out = Vec::new();
                for (name, value) in map.iter_mut() {
                    let (items, field) = match (name.as_str(), value) {
                        ("text", Value::String(s)) => {
                            out.push(s);
                            continue;
                        }
                        ("segments", Value::Array(items)) => (items, "text"),
                        ("words", Value::Array(items)) => (items, "word"),
                        _ => continue,
                    };
                    for item in items {
                        if let Some(Value::String(s)) = item.get_mut(field) {
                            out.push(s);
                        }
                    }
                }
                out
            }
        }
    }

    /// Drops the timed words of a verbose answer. They cannot be kept in step
    /// with a text that was rewritten.
    pub fn drop_words(&mut self) {
        if let Transcript::Json(map, _) = self {
            map.remove("words");
        }
    }

    /// The transcript as the body of an answer.
    #[must_use]
    pub fn render(&self) -> Vec<u8> {
        match self {
            Transcript::Json(map, _) => json!(map).to_string().into_bytes(),
            Transcript::Text(t) => t.clone().into_bytes(),
            Transcript::Subtitles(pieces, _) => {
                let mut out = String::new();
                for piece in pieces {
                    match piece {
                        Piece::Kept(t) => out.push_str(t),
                        Piece::Cue { text, breaks } => render_cue(&mut out, text, breaks),
                    }
                }
                out.into_bytes()
            }
        }
    }
}

/// Writes the text of a cue. A rewrite may have changed the number of lines.
/// An empty line would end the cue, so none is written. The last line gets the
/// break the last line had: it stood before what follows, and another one could
/// make a single `\r\n` of a `\r` and the blank line after it.
fn render_cue(out: &mut String, text: &str, breaks: &[String]) {
    let last = breaks.last().map_or("\n", String::as_str);
    let mut lines = text
        .split(['\n', '\r'])
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .peekable();
    if lines.peek().is_none() && out.ends_with('\r') {
        out.push_str(last);
    }
    while let Some((i, line)) = lines.next() {
        out.push_str(line);
        out.push_str(if lines.peek().is_none() {
            last
        } else {
            match breaks.get(i).map_or(last, String::as_str) {
                "" => "\n",
                own => own,
            }
        });
    }
}

/// The lines of a text with the break after each: `\r\n`, `\n` or a lone
/// `\r` (some providers end lines so).
fn lines_with_breaks(mut rest: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    while !rest.is_empty() {
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let (line, tail) = rest.split_at(end);
        let width = if tail.starts_with("\r\n") {
            2
        } else {
            tail.len().min(1)
        };
        let (eol, next) = tail.split_at(width);
        out.push((line, eol));
        rest = next;
    }
    out
}

/// Splits a subtitle file into pieces. A cue begins at a line with `-->`; its
/// text runs to the next blank line.
fn subtitle_pieces(raw: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut in_cue = false;
    for (line, eol) in lines_with_breaks(raw) {
        if in_cue && !line.trim().is_empty() {
            if let Some(Piece::Cue { text, breaks }) = pieces.last_mut() {
                text.push('\n');
                text.push_str(line);
                breaks.push(eol.to_owned());
            } else {
                pieces.push(Piece::Cue {
                    text: line.to_owned(),
                    breaks: vec![eol.to_owned()],
                });
            }
        } else {
            // A blank line has no `-->`: it ends the cue.
            in_cue = line.contains("-->");
            pieces.push(Piece::Kept(format!("{line}{eol}")));
        }
    }
    pieces
}

/// Reads the answer of a provider of this `kind` to a request for `format`.
///
/// # Errors
/// `Provider` for an error status, `Malformed` for an answer that is not in
/// the format or has no text, `Unsupported` for a provider without audio.
pub fn parse_transcription_response(
    kind: ProviderKind,
    format: TextFormat,
    status: u16,
    body: &[u8],
) -> Result<TranscriptAnswer, TranslateError> {
    if !kind.supports_audio() {
        return Err(not_supported(kind));
    }
    if status >= 400 {
        return Err(provider_error(status, body));
    }
    let malformed = |m: &str| TranslateError::Malformed(m.into());
    if matches!(format, TextFormat::Json | TextFormat::VerboseJson) {
        let mut wire: Map<String, Value> =
            serde_json::from_slice(body).map_err(|e| TranslateError::Malformed(e.to_string()))?;
        if !wire.get("text").is_some_and(Value::is_string) {
            return Err(malformed("the answer has no text"));
        }
        wire.retain(|name, _| {
            [
                "task", "language", "duration", "text", "words", "segments", "usage",
            ]
            .contains(&name.as_str())
        });
        let usage = wire.get("usage").and_then(usage);
        return Ok(TranscriptAnswer {
            transcript: Transcript::Json(wire, format),
            usage,
        });
    }
    let text = std::str::from_utf8(body).map_err(|_| malformed("the answer is not text"))?;
    let transcript = if format == TextFormat::Text {
        Transcript::Text(text.to_owned())
    } else {
        Transcript::Subtitles(subtitle_pieces(text), format)
    };
    Ok(TranscriptAnswer {
        transcript,
        usage: None,
    })
}

fn usage(wire: &Value) -> Option<AudioUsage> {
    let count = |name: &str| wire.get(name).and_then(Value::as_u64).map(saturate);
    let usage = AudioUsage {
        input_tokens: count("input_tokens"),
        output_tokens: count("output_tokens"),
        seconds: wire.get("seconds").and_then(Value::as_f64),
    };
    let reported =
        usage.input_tokens.is_some() || usage.output_tokens.is_some() || usage.seconds.is_some();
    reported.then_some(usage)
}

// ---------------------------------------------------------------------
// Speech
// ---------------------------------------------------------------------

/// The voice that speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Voice {
    /// A built-in voice, by its name.
    Name(String),
    /// A custom voice, by its id.
    Id(String),
}

/// A request to speak a text.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SpeechRequest {
    /// The model the caller asked for.
    pub model: String,
    /// The text, at most [`MAX_SPEECH_CHARS`] characters.
    pub input: String,
    /// The voice.
    pub voice: Voice,
    /// `mp3` (the provider's default), `opus`, `aac`, `flac`, `wav` or `pcm`.
    pub response_format: Option<String>,
    /// From 0.25 to 4.
    pub speed: Option<f64>,
    /// How to speak; the `tts-1` models take none.
    pub instructions: Option<String>,
}

impl SpeechRequest {
    /// A request with nothing else set.
    #[must_use]
    pub fn new(model: impl Into<String>, input: impl Into<String>, voice: Voice) -> Self {
        Self {
            model: model.into(),
            input: input.into(),
            voice,
            response_format: None,
            speed: None,
            instructions: None,
        }
    }

    fn check(&self) -> Result<(), TranslateError> {
        if self.model.is_empty() {
            return Err(invalid("model is required"));
        }
        if self.input.is_empty() {
            return Err(invalid("input is required"));
        }
        if self.input.chars().count() > MAX_SPEECH_CHARS {
            return Err(invalid(&format!(
                "input must be at most {MAX_SPEECH_CHARS} characters"
            )));
        }
        let (Voice::Name(voice) | Voice::Id(voice)) = &self.voice;
        if voice.is_empty() {
            return Err(invalid("voice must not be empty"));
        }
        let known = |f: &String| SPEECH_FORMATS.contains(&f.as_str());
        if !self.response_format.iter().all(known) {
            return Err(invalid(
                "response_format must be one of mp3, opus, aac, flac, wav, pcm",
            ));
        }
        if self.speed.is_some_and(|s| !(0.25..=4.0).contains(&s)) {
            return Err(invalid("speed must be between 0.25 and 4.0"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct WireSpeech {
    model: String,
    input: String,
    voice: Value,
    #[serde(default)]
    response_format: Option<String>,
    #[serde(default)]
    speed: Option<f64>,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    stream_format: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Reads the body of a client's request for speech.
///
/// # Errors
/// `InvalidRequest` for a body that is too large, is not JSON, does not have
/// the shape of the format or holds a value out of range; `Unsupported` for
/// `stream_format: "sse"` and for fields that are not known here.
pub fn parse_speech(body: &[u8]) -> Result<SpeechRequest, TranslateError> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the request body is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    let wire: WireSpeech = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    reject_unknown(&wire.extra, &[])?;
    // The answer is the audio itself, not events.
    match wire.stream_format.as_deref() {
        None | Some("audio") => {}
        Some("sse") => {
            return Err(TranslateError::Unsupported(
                "stream_format sse is not supported".into(),
            ));
        }
        Some(_) => return Err(invalid("stream_format must be one of sse, audio")),
    }
    let voice = match &wire.voice {
        Value::String(name) => Some(Voice::Name(name.clone())),
        Value::Object(o) if o.len() == 1 => o
            .get("id")
            .and_then(Value::as_str)
            .map(|id| Voice::Id(id.to_owned())),
        _ => None,
    };
    let request = SpeechRequest {
        model: wire.model,
        input: wire.input,
        voice: voice
            .ok_or_else(|| invalid("voice must be a voice name or an object with an id"))?,
        response_format: wire.response_format,
        speed: wire.speed,
        instructions: wire.instructions,
    };
    request.check()?;
    Ok(request)
}

/// The request for the target.
///
/// # Errors
/// `Unsupported` for a provider without audio; `InvalidRequest` for a value
/// out of range, for instructions to a model that takes none, and for an Azure
/// target without a deployment or a version.
pub fn build_speech(target: &Target, req: &SpeechRequest) -> Result<HttpRequest, TranslateError> {
    let Some(http) = openai_post(target, "audio/speech") else {
        return Err(not_supported(target.kind));
    };
    let mut http = http?;
    req.check()?;
    if req.instructions.is_some() && is_model(target, "tts-1") {
        return Err(invalid("instructions are not supported by tts-1 models"));
    }
    let voice = match &req.voice {
        Voice::Name(name) => json!(name),
        Voice::Id(id) => json!({ "id": id }),
    };
    let mut body = Map::new();
    if target.kind == ProviderKind::OpenAi {
        body.insert("model".into(), json!(target.model));
    }
    body.insert("input".into(), json!(req.input));
    body.insert("voice".into(), voice);
    if let Some(format) = &req.response_format {
        body.insert("response_format".into(), json!(format));
    }
    if let Some(speed) = req.speed {
        body.insert("speed".into(), json!(speed));
    }
    if let Some(instructions) = &req.instructions {
        body.insert("instructions".into(), json!(instructions));
    }
    http.body = Value::Object(body).to_string().into_bytes();
    Ok(http)
}

/// Spoken audio. Its `Debug` text shows the length of the audio, not the
/// audio.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Speech {
    /// The audio's content type.
    pub content_type: String,
    /// The audio.
    pub audio: Vec<u8>,
}

impl fmt::Debug for Speech {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speech")
            .field("content_type", &self.content_type)
            .field("audio", &self.audio.len())
            .finish()
    }
}

/// The content type of speech in `format`; `mp3` when none is named.
#[must_use]
pub fn speech_content_type(format: Option<&str>) -> &'static str {
    match format {
        Some("opus") => "audio/opus",
        Some("aac") => "audio/aac",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("pcm") => "audio/pcm",
        _ => "audio/mpeg",
    }
}

/// Reads the answer of a provider of this `kind` to a request for speech in
/// `format`. `content_type` is the answer's header; when it names no audio,
/// the format says what the audio is.
///
/// # Errors
/// `Provider` for an error status, `Malformed` for an answer that is empty or
/// is text or JSON, `Unsupported` for a provider without audio.
pub fn parse_speech_response(
    kind: ProviderKind,
    format: Option<&str>,
    status: u16,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Result<Speech, TranslateError> {
    if !kind.supports_audio() {
        return Err(not_supported(kind));
    }
    if status >= 400 {
        return Err(provider_error(status, &body));
    }
    let given = content_type.unwrap_or_default().trim().to_ascii_lowercase();
    if body.is_empty() || given.starts_with("text/") || given.starts_with("application/json") {
        return Err(TranslateError::Malformed("the answer has no audio".into()));
    }
    let content_type = if given.starts_with("audio/") {
        given
    } else {
        speech_content_type(format).to_owned()
    };
    Ok(Speech {
        content_type,
        audio: body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "marker-secret-key";

    fn target(kind: ProviderKind, model: &str) -> Target {
        Target::new(kind, "https://h.example/v1/", Some(KEY.into()), model)
    }

    fn azure(deployment: &str) -> Target {
        let mut target = target(ProviderKind::Azure, "alias");
        target.base_url = "https://h.example/".into();
        target.deployment = Some(deployment.into());
        target.api_version = Some("2024-06-01".into());
        target
    }

    fn file() -> AudioFile {
        AudioFile::new("a.mp3", "audio/mpeg", b"\x00\xffID3 bytes".to_vec())
    }

    fn form(task: Task, fields: &[(&str, &str)]) -> Result<TranscribeRequest, TranslateError> {
        let fields: Vec<_> = fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        parse_transcription(task, &fields, file())
    }

    fn header<'a>(http: &'a HttpRequest, name: &str) -> Vec<&'a str> {
        http.headers
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// The parts of a multipart body, split at the boundary its content type
    /// names: head and content of each.
    fn parts(http: &HttpRequest) -> Vec<(String, Vec<u8>)> {
        let types = header(http, "content-type");
        assert_eq!(types.len(), 1, "{types:?}");
        let boundary = types[0]
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
        let first = format!("--{boundary}\r\n");
        let next = format!("\r\n--{boundary}");
        let mut rest = http.body.strip_prefix(first.as_bytes()).unwrap();
        let mut out = Vec::new();
        loop {
            let head = find(rest, b"\r\n\r\n").unwrap();
            let end = find(rest, next.as_bytes()).unwrap();
            let name = String::from_utf8(rest[..head].to_vec()).unwrap();
            out.push((name, rest[head + 4..end].to_vec()));
            rest = &rest[end + next.len()..];
            if rest == b"--\r\n" {
                return out;
            }
            rest = rest.strip_prefix(b"\r\n").unwrap();
        }
    }

    fn text_part(name: &str, value: &str) -> (String, Vec<u8>) {
        let head = format!("content-disposition: form-data; name=\"{name}\"");
        (head, value.as_bytes().to_vec())
    }

    #[test]
    fn every_documented_field_of_a_form_is_read() {
        let r = form(
            Task::Transcription,
            &[
                ("model", "whisper-1"),
                ("language", "en"),
                ("prompt", "hi"),
                ("response_format", "verbose_json"),
                ("temperature", " 0.2"),
                ("timestamp_granularities[]", "word"),
                ("timestamp_granularities", "segment"),
                ("timestamp_granularities[]", "word"),
                ("stream", "false"),
            ],
        )
        .unwrap();
        let mut want = TranscribeRequest::new(Task::Transcription, "whisper-1", file());
        want.language = Some("en".into());
        want.prompt = Some("hi".into());
        want.response_format = TextFormat::VerboseJson;
        want.temperature = Some(0.2);
        want.timestamp_granularities = vec!["word".into(), "segment".into()];
        assert_eq!(r, want);
        for (name, format) in [
            ("json", TextFormat::Json),
            ("text", TextFormat::Text),
            ("srt", TextFormat::Srt),
            ("vtt", TextFormat::Vtt),
        ] {
            let r = form(
                Task::Translation,
                &[("model", "m"), ("response_format", name)],
            );
            assert_eq!(r.unwrap().response_format, format);
            assert_eq!(format.as_str(), name);
        }
        // An empty field is one that is not set.
        let r = form(
            Task::Transcription,
            &[("model", "m"), ("language", ""), ("prompt", "")],
        );
        assert_eq!(
            r.unwrap(),
            TranscribeRequest::new(Task::Transcription, "m", file())
        );
    }

    #[test]
    fn fields_that_are_not_carried_are_refused() {
        for (task, name, value) in [
            (Task::Transcription, "stream", "true"),
            (Task::Transcription, "include[]", "logprobs"),
            (Task::Transcription, "chunking_strategy", "auto"),
            (Task::Transcription, "known_speaker_names[]", "a"),
            (Task::Transcription, "whatever", "1"),
            // A translation is always English and has no times.
            (Task::Translation, "language", "en"),
            (Task::Translation, "timestamp_granularities[]", "word"),
        ] {
            let e = form(task, &[("model", "m"), (name, value)]).unwrap_err();
            assert!(matches!(e, TranslateError::Unsupported(_)), "{name}: {e:?}");
        }
        let mut r = TranscribeRequest::new(Task::Translation, "m", file());
        r.language = Some("en".into());
        let e = build_transcription(&target(ProviderKind::OpenAi, "m"), &r).unwrap_err();
        assert!(matches!(e, TranslateError::Unsupported(_)), "{e:?}");
    }

    #[test]
    fn the_values_of_a_form_are_checked() {
        for fields in [
            &[][..],
            &[("model", "")],
            &[("model", "m"), ("response_format", "diarized_json")],
            &[("model", "m"), ("temperature", "1.5")],
            &[("model", "m"), ("temperature", "NaN")],
            &[("model", "m"), ("temperature", "hot")],
            &[("model", "m"), ("timestamp_granularities[]", "word")],
            &[
                ("model", "m"),
                ("response_format", "verbose_json"),
                ("timestamp_granularities[]", "line"),
            ],
            &[("model", "m"), ("model", "n")],
        ] {
            let e = form(Task::Transcription, fields).unwrap_err();
            assert!(
                matches!(e, TranslateError::InvalidRequest(_)),
                "{fields:?}: {e:?}"
            );
        }
    }

    #[test]
    fn a_file_must_be_there_be_small_enough_and_fit_a_header() {
        let model = [("model".to_owned(), "m".to_owned())];
        for bad in [
            AudioFile::new("a.mp3", "audio/mpeg", Vec::new()),
            AudioFile::new("a.mp3", "audio/mpeg", vec![0; MAX_REQUEST_BYTES + 1]),
            AudioFile::new("", "audio/mpeg", vec![1]),
            AudioFile::new("a\r\nx: y", "audio/mpeg", vec![1]),
            AudioFile::new("a.mp3", "audio/mpeg\r\nx: y", vec![1]),
        ] {
            let e = parse_transcription(Task::Transcription, &model, bad.clone()).unwrap_err();
            assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
            let r = TranscribeRequest::new(Task::Transcription, "m", bad);
            build_transcription(&target(ProviderKind::OpenAi, "m"), &r).unwrap_err();
        }
        // The text fields count too.
        let long = [("prompt".to_owned(), "a".repeat(MAX_REQUEST_BYTES))];
        parse_transcription(Task::Transcription, &long, file()).unwrap_err();
    }

    #[test]
    fn the_upload_has_every_field_and_the_exact_file() {
        let mut r = TranscribeRequest::new(Task::Transcription, "alias", file());
        r.language = Some("de".into());
        r.prompt = Some("two\r\nlines".into());
        r.temperature = Some(0.0);
        r.response_format = TextFormat::VerboseJson;
        r.timestamp_granularities = vec!["word".into()];
        let http = build_transcription(&target(ProviderKind::OpenAi, "whisper-1"), &r).unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://h.example/v1/audio/transcriptions");
        assert_eq!(header(&http, "authorization"), [format!("Bearer {KEY}")]);
        let file_head = "content-disposition: form-data; name=\"file\"; filename=\"a.mp3\"\r\n\
                         content-type: audio/mpeg";
        let common = [
            text_part("response_format", "verbose_json"),
            text_part("language", "de"),
            text_part("prompt", "two\r\nlines"),
            text_part("temperature", "0"),
            text_part("timestamp_granularities[]", "word"),
            (file_head.to_owned(), file().bytes),
        ];
        let mut want = vec![text_part("model", "whisper-1")];
        want.extend(common.clone());
        assert_eq!(parts(&http), want);

        // Azure names the model in the address.
        let http = build_transcription(&azure("my dep"), &r).unwrap();
        assert_eq!(
            http.url,
            "https://h.example/openai/deployments/my%20dep/audio/transcriptions?api-version=2024-06-01"
        );
        assert_eq!(header(&http, "api-key"), [KEY]);
        assert_eq!(parts(&http), common);

        r = TranscribeRequest::new(Task::Translation, "alias", file());
        let http = build_transcription(&target(ProviderKind::OpenAi, "whisper-1"), &r).unwrap();
        assert_eq!(http.url, "https://h.example/v1/audio/translations");
    }

    #[test]
    fn nothing_in_a_form_can_end_a_part() {
        let mut r = TranscribeRequest::new(Task::Transcription, "m", file());
        r.file.name = "a\"; name=\"model.mp3".into();
        r.file.content_type = String::new();
        r.file.bytes = format!("x\r\n--{BOUNDARY}00000000\r\n\r\n--{BOUNDARY}00000002--").into();
        r.prompt = Some(format!("--{BOUNDARY}00000001--"));
        let http = build_transcription(&target(ProviderKind::OpenAi, "m"), &r).unwrap();
        let types = header(&http, "content-type");
        assert_eq!(
            types,
            [format!("multipart/form-data; boundary={BOUNDARY}00000003")]
        );
        let parts = parts(&http);
        assert_eq!(parts.len(), 4);
        assert_eq!(
            parts[3].0,
            "content-disposition: form-data; name=\"file\"; filename=\"a%22; name=%22model.mp3\"\r\n\
             content-type: application/octet-stream"
        );
        assert_eq!(parts[3].1, r.file.bytes);
    }

    #[test]
    fn the_gpt_4o_models_answer_in_json_or_text_only() {
        let mut r = TranscribeRequest::new(Task::Transcription, "alias", file());
        let targets = [
            target(ProviderKind::OpenAi, "gpt-4o-transcribe"),
            azure("gpt-4o-mini-transcribe"),
        ];
        for t in &targets {
            r.response_format = TextFormat::Text;
            build_transcription(t, &r).unwrap();
            for format in [TextFormat::VerboseJson, TextFormat::Srt, TextFormat::Vtt] {
                r.response_format = format;
                let e = build_transcription(t, &r).unwrap_err();
                assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
            }
        }
    }

    #[test]
    fn providers_without_audio_are_refused() {
        let upload = TranscribeRequest::new(Task::Transcription, "m", file());
        let speech = SpeechRequest::new("m", "hi", Voice::Name("alloy".into()));
        for kind in [
            ProviderKind::Anthropic,
            ProviderKind::Gemini,
            ProviderKind::Responses,
        ] {
            assert!(!kind.supports_audio());
            let t = target(kind, "m");
            for e in [
                build_transcription(&t, &upload).unwrap_err(),
                build_speech(&t, &speech).unwrap_err(),
                parse_transcription_response(kind, TextFormat::Json, 200, b"{}").unwrap_err(),
                parse_speech_response(kind, None, 200, None, vec![1]).unwrap_err(),
            ] {
                assert!(matches!(e, TranslateError::Unsupported(_)), "{e:?}");
                assert!(!format!("{e:?} {e}").contains(KEY));
            }
        }
        // An Azure target needs its deployment and version.
        for t in [target(ProviderKind::Azure, "m"), azure("..")] {
            build_transcription(&t, &upload).unwrap_err();
            build_speech(&t, &speech).unwrap_err();
        }
    }

    #[test]
    fn debug_text_shows_no_audio_and_no_key() {
        let r = TranscribeRequest::new(Task::Transcription, "m", file());
        assert!(format!("{r:?}").contains("bytes: 11"), "{r:?}");
        let http = build_transcription(&target(ProviderKind::OpenAi, "m"), &r).unwrap();
        assert!(!format!("{http:?}").contains(KEY), "{http:?}");
        let s = parse_speech_response(ProviderKind::OpenAi, None, 200, None, vec![7; 5]).unwrap();
        assert!(format!("{s:?}").contains("audio: 5"), "{s:?}");
    }

    fn answer(format: TextFormat, body: &str) -> TranscriptAnswer {
        parse_transcription_response(ProviderKind::OpenAi, format, 200, body.as_bytes()).unwrap()
    }

    fn rendered(answer: &TranscriptAnswer) -> String {
        String::from_utf8(answer.transcript.render()).unwrap()
    }

    #[test]
    fn a_json_answer_is_cut_and_shows_its_text() {
        let body = json!({
            "task": "transcribe", "language": "en", "duration": 1.5, "text": "call me",
            "segments": [{"id": 0, "start": 0.0, "end": 1.0, "text": " call me", "tokens": [1]}],
            "words": [{"word": "call", "start": 0.0, "end": 0.5}],
            "usage": {"type": "tokens", "input_tokens": 14, "output_tokens": 3, "total_tokens": 17},
            "secret_extra": "x"
        });
        let mut a = answer(TextFormat::VerboseJson, &body.to_string());
        let counts = a.usage.unwrap();
        assert_eq!(
            (counts.input_tokens, counts.output_tokens, counts.seconds),
            (Some(14), Some(3), None)
        );
        assert_eq!(a.transcript.content_type(), "application/json");
        assert_eq!(a.transcript.slots().len(), 3);
        for slot in a.transcript.slots() {
            *slot = "X".into();
        }
        a.transcript.drop_words();
        let v: Value = serde_json::from_slice(&a.transcript.render()).unwrap();
        assert_eq!(v["text"], "X");
        assert_eq!(v["segments"][0]["text"], "X");
        assert_eq!(v["segments"][0]["start"], 0.0);
        assert!(v.get("words").is_none() && v.get("secret_extra").is_none());
    }

    #[test]
    fn counts_that_are_not_reported_are_not_zero() {
        let usage = |usage: &str| {
            answer(
                TextFormat::Json,
                &format!(r#"{{"text":"a","usage":{usage}}}"#),
            )
            .usage
        };
        let timed = usage(r#"{"type":"duration","seconds":9}"#).unwrap();
        assert_eq!((timed.input_tokens, timed.seconds), (None, Some(9.0)));
        let half = usage(r#"{"input_tokens":4}"#).unwrap();
        assert_eq!((half.input_tokens, half.output_tokens), (Some(4), None));
        assert_eq!(usage("{}"), None);
        assert_eq!(usage("null"), None);
        assert_eq!(answer(TextFormat::Json, r#"{"text":"a"}"#).usage, None);
    }

    #[test]
    fn subtitles_show_the_whole_text_of_each_cue() {
        let srt = "1\r\n00:00:00,000 --> 00:00:01,000\r\nCall 555\r\nsecond line\r\n\r\n\
                   2\r\n00:00:01,000 --> 00:00:02,000\r\nbye\r\n";
        let mut a = answer(TextFormat::Srt, srt);
        assert_eq!(rendered(&a), srt);
        let slots = a.transcript.slots();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], "Call 555\nsecond line");
        for slot in slots {
            *slot = slot.replace("555", "[X]");
        }
        assert_eq!(rendered(&a), srt.replace("555", "[X]"));

        let vtt = "WEBVTT\n\nNOTE x\n\nid1\n00:00.000 --> 00:01.000\nhello\n";
        let mut a = answer(TextFormat::Vtt, vtt);
        assert_eq!(a.transcript.slots().len(), 1);
        assert_eq!(rendered(&a), vtt);
        assert_eq!(a.transcript.content_type(), "text/vtt; charset=utf-8");
    }

    #[test]
    fn a_rewritten_cue_stays_one_cue() {
        let srt = "1\n00:00:00,000 --> 00:00:01,000\ncard 4111 1111\n1111 1111 ok\n\n\
                   2\n00:00:01,000 --> 00:00:02,000\nnext";
        let mut a = answer(TextFormat::Srt, srt);
        assert_eq!(rendered(&a), srt);
        // A phrase over the break becomes one line; a blank line would end
        // the cue; the last line of the file had no break.
        *a.transcript.slots()[0] = "card [CARD] ok".into();
        *a.transcript.slots()[1] = "one\r\n\r\ntwo\n".into();
        assert_eq!(
            rendered(&a),
            "1\n00:00:00,000 --> 00:00:01,000\ncard [CARD] ok\n\n\
             2\n00:00:01,000 --> 00:00:02,000\none\ntwo"
        );
        *a.transcript.slots()[1] = "\n".into();
        assert!(rendered(&a).ends_with("00:00:02,000\n"));
    }

    #[test]
    fn a_shorter_rewrite_keeps_the_blank_line_after_a_cue() {
        let raw = "0 --> 1\rone\rtwo\n\n1 --> 2\nthree";
        for (text, cues) in [("one", 2), ("", 1)] {
            let read = |body: &[u8]| {
                parse_transcription_response(ProviderKind::OpenAi, TextFormat::Srt, 200, body)
                    .unwrap()
                    .transcript
            };
            let mut transcript = read(raw.as_bytes());
            *transcript.slots()[0] = text.into();
            let mut again = read(&transcript.render());
            let slots = again.slots();
            assert_eq!(slots.len(), cues, "{text:?}");
            assert_eq!(slots[cues - 1], "three", "{text:?}");
        }
    }

    #[test]
    fn a_lone_carriage_return_is_a_line_break() {
        let srt = "1\r00:00:00,000 --> 00:00:01,000\rmail a@b.co\r\r\
                   2\r00:00:01,000 --> 00:00:02,000\rbye\r";
        let mut a = answer(TextFormat::Srt, srt);
        let slots = a.transcript.slots();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], "mail a@b.co");
        *a.transcript.slots()[0] = "mail [EMAIL]".into();
        assert_eq!(rendered(&a), srt.replace("a@b.co", "[EMAIL]"));
    }

    #[test]
    fn transcripts_that_are_not_in_the_format_are_refused() {
        let read = |format, status, body: &[u8]| {
            parse_transcription_response(ProviderKind::OpenAi, format, status, body)
        };
        for body in ["not json", "[]", "{}", r#"{"text":7}"#] {
            let e = read(TextFormat::Json, 200, body.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::Malformed(_)), "{body}: {e:?}");
        }
        let e = read(TextFormat::Srt, 200, b"\xff").unwrap_err();
        assert!(matches!(e, TranslateError::Malformed(_)), "{e:?}");
        let e = read(TextFormat::Text, 500, b"{}").unwrap_err();
        assert!(
            matches!(e, TranslateError::Provider { status: 500, .. }),
            "{e:?}"
        );
        let mut a = read(TextFormat::Text, 200, b"hello").unwrap();
        assert_eq!(a.transcript.slots(), ["hello"]);
        assert_eq!(a.transcript.render(), b"hello");
    }

    #[test]
    fn every_documented_field_of_speech_is_read() {
        let r = parse_speech(
            br#"{"model":"m","input":"hi","voice":"alloy","response_format":"wav","speed":1.5,
            "instructions":"calm","stream_format":"audio","unset":null}"#,
        )
        .unwrap();
        let mut want = SpeechRequest::new("m", "hi", Voice::Name("alloy".into()));
        want.response_format = Some("wav".into());
        want.speed = Some(1.5);
        want.instructions = Some("calm".into());
        assert_eq!(r, want);
        let r = parse_speech(br#"{"model":"m","input":"hi","voice":{"id":"voice_1"}}"#).unwrap();
        assert_eq!(r.voice, Voice::Id("voice_1".into()));
    }

    #[test]
    fn the_values_of_speech_are_checked() {
        let long = format!(
            r#"{{"model":"m","input":"{}","voice":"a"}}"#,
            "é".repeat(MAX_SPEECH_CHARS + 1)
        );
        for body in [
            r#"{"input":"hi","voice":"a"}"#,
            r#"{"model":"","input":"hi","voice":"a"}"#,
            r#"{"model":"m","voice":"a"}"#,
            r#"{"model":"m","input":"","voice":"a"}"#,
            r#"{"model":"m","input":"hi"}"#,
            r#"{"model":"m","input":"hi","voice":""}"#,
            r#"{"model":"m","input":"hi","voice":7}"#,
            r#"{"model":"m","input":"hi","voice":{"id":"a","x":1}}"#,
            r#"{"model":"m","input":"hi","voice":{"id":7}}"#,
            r#"{"model":"m","input":"hi","voice":"a","speed":5}"#,
            r#"{"model":"m","input":"hi","voice":"a","response_format":"ogg"}"#,
            r#"{"model":"m","input":"hi","voice":"a","stream_format":"x"}"#,
            &long,
        ] {
            let e = parse_speech(body.as_bytes()).unwrap_err();
            assert!(
                matches!(e, TranslateError::InvalidRequest(_)),
                "{body}: {e:?}"
            );
        }
        for body in [
            r#"{"model":"m","input":"hi","voice":"a","stream_format":"sse"}"#,
            r#"{"model":"m","input":"hi","voice":"a","stream":true}"#,
        ] {
            let e = parse_speech(body.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::Unsupported(_)), "{body}: {e:?}");
        }
        parse_speech(&vec![b' '; MAX_REQUEST_BYTES + 1]).unwrap_err();
    }

    #[test]
    fn speech_is_asked_for_per_provider() {
        let mut r = SpeechRequest::new("alias", "hi", Voice::Name("alloy".into()));
        r.speed = Some(2.0);
        r.instructions = Some("calm".into());
        let http = build_speech(&target(ProviderKind::OpenAi, "gpt-4o-mini-tts"), &r).unwrap();
        assert_eq!(http.url, "https://h.example/v1/audio/speech");
        assert_eq!(header(&http, "content-type"), ["application/json"]);
        let body: Value = serde_json::from_slice(&http.body).unwrap();
        assert_eq!(
            body,
            json!({"model": "gpt-4o-mini-tts", "input": "hi", "voice": "alloy", "speed": 2.0,
                "instructions": "calm"})
        );
        r.voice = Voice::Id("v1".into());
        r.response_format = Some("opus".into());
        let http = build_speech(&azure("tts"), &r).unwrap();
        assert_eq!(
            http.url,
            "https://h.example/openai/deployments/tts/audio/speech?api-version=2024-06-01"
        );
        let body: Value = serde_json::from_slice(&http.body).unwrap();
        assert_eq!(
            body,
            json!({"input": "hi", "voice": {"id": "v1"}, "response_format": "opus", "speed": 2.0,
                "instructions": "calm"})
        );
        for t in [target(ProviderKind::OpenAi, "tts-1-hd"), azure("tts-1")] {
            build_speech(&t, &r).unwrap_err();
        }
    }

    #[test]
    fn an_answer_to_speech_is_audio() {
        let read = |format, status, content_type, body: &[u8]| {
            parse_speech_response(
                ProviderKind::OpenAi,
                format,
                status,
                content_type,
                body.to_vec(),
            )
        };
        let s = read(None, 200, Some("Audio/WAV"), b"RIFF").unwrap();
        assert_eq!(
            (s.content_type.as_str(), &s.audio[..]),
            ("audio/wav", &b"RIFF"[..])
        );
        for (format, want) in [
            (None, "audio/mpeg"),
            (Some("mp3"), "audio/mpeg"),
            (Some("opus"), "audio/opus"),
            (Some("aac"), "audio/aac"),
            (Some("flac"), "audio/flac"),
            (Some("wav"), "audio/wav"),
            (Some("pcm"), "audio/pcm"),
        ] {
            let s = read(format, 200, Some("application/octet-stream"), b"x").unwrap();
            assert_eq!(s.content_type, want);
            assert_eq!(read(format, 200, None, b"x").unwrap().content_type, want);
        }
        for (content_type, body) in [
            (Some("audio/mpeg"), &b""[..]),
            (Some("application/json"), b"{}"),
            (Some("text/html; charset=utf-8"), b"<p>"),
        ] {
            let e = read(None, 200, content_type, body).unwrap_err();
            assert!(matches!(e, TranslateError::Malformed(_)), "{e:?}");
        }
        let e = read(None, 429, Some("application/json"), b"{}").unwrap_err();
        assert!(
            matches!(e, TranslateError::Provider { status: 429, .. }),
            "{e:?}"
        );
    }
}
