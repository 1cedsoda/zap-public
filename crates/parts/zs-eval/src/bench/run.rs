//! A method at work on one document: reader, extractor, checker, and the combinations.

use super::answer::{self, Answer, Field, SaidPages, Shape};
use super::client::{Client, Fault, Raw, Request, Usage};
use super::config::{Combine, Config, ExtractorKind, Method, Model, PageIndex, Pages, ReaderKind};
use super::rules;
use super::score::same_section;
use crate::docs::Cache;
use crate::truth::format::Target;
use crate::truth::{Ask as Question, Asked, png_size, vocab};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use zs_extract::{Hint, PageText};

/// One document read for one part: what every method is told.
pub struct Job {
    pub case: String,
    pub class: String,
    pub sha256: String,
    pub target: Target,
    pub asked: Asked,
    /// What the part's category asks; the pins and ratings where it has none.
    pub asks: Vec<Question>,
    /// The cells of value tables to answer, told by page, row and column.
    pub cells: Vec<String>,
    /// The pins to answer when there are too many.
    pub sample: Option<Vec<String>>,
    pub text: PageText,
}

pub struct Image {
    pub page: u32,
    pub png: Vec<u8>,
}

/// What a reader makes of some pages.
#[derive(Default)]
pub struct Reading {
    pub text: Option<PageText>,
    pub images: Vec<Image>,
}

/// Turns pages into text or images. Another OCR (B) and the labelled text (C) are further readers that give
/// `Reading::text`.
pub trait Reader {
    fn read(&self, job: &Job, pages: &[u32]) -> Result<Reading, String>;
}

pub trait Extractor {
    fn extract(&self, job: &Job, reading: &Reading, notes: &mut Vec<Note>) -> Result<Answer, Fault>;
}

/// Finds what is wrong with an answer without knowing the right one.
pub trait Checker {
    fn check(&self, job: &Job, answer: &Answer) -> Vec<String>;
}

struct Text;

impl Reader for Text {
    fn read(&self, job: &Job, pages: &[u32]) -> Result<Reading, String> {
        let mut text = job.text.clone();
        text.pages.retain(|p| pages.contains(&p.number));
        Ok(Reading {
            text: Some(text),
            images: Vec::new(),
        })
    }
}

struct Images<'a> {
    cache: &'a Cache,
    dpi: u32,
}

impl Reader for Images<'_> {
    fn read(&self, job: &Job, pages: &[u32]) -> Result<Reading, String> {
        let pdf = self.cache.pdf(&job.sha256)?;
        let images = pages
            .iter()
            .map(|p| {
                let png = zs_extract::render_page(&pdf, *p, self.dpi)?;
                Ok(Image { page: *p, png })
            })
            .collect::<Result<_, String>>()?;
        Ok(Reading { text: None, images })
    }
}

struct Nothing;

impl Reader for Nothing {
    fn read(&self, _: &Job, _: &[u32]) -> Result<Reading, String> {
        Ok(Reading::default())
    }
}

struct Heuristics<'a> {
    cache: &'a Cache,
}

impl Extractor for Heuristics<'_> {
    fn extract(&self, job: &Job, reading: &Reading, _: &mut Vec<Note>) -> Result<Answer, Fault> {
        let mut doc = reading.text.clone().unwrap_or_default();
        let hint = Hint {
            mpn: job.target.part.clone(),
            package: Some(job.target.package_as_printed.clone()),
            pin_count: Some(job.target.terminals),
        };
        let got = crate::eval::extract(self.cache, &job.sha256, &mut doc, &hint);
        Ok(answer::of_extraction(&got, &job.asked))
    }
}

/// A call that was answered, now or in an earlier run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub purpose: String,
    pub request: String,
    pub model: String,
    pub usage: Option<Usage>,
    pub seconds: f64,
    /// In the provider's credits, where it says so.
    #[serde(default)]
    pub cost: Option<f64>,
}

pub struct Prompts(BTreeMap<String, String>);

impl Prompts {
    pub fn load(dir: &std::path::Path) -> Result<Prompts, String> {
        let err = |e: std::io::Error| format!("{}: {e}", dir.display());
        let mut out = BTreeMap::new();
        for e in std::fs::read_dir(dir).map_err(err)? {
            let p = e.map_err(err)?.path();
            if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                out.insert(n.to_owned(), std::fs::read_to_string(&p).map_err(err)?);
            }
        }
        Ok(Prompts(out))
    }

    fn fill(&self, name: &str, with: &[(&str, &str)]) -> Result<String, Fault> {
        let mut t = self
            .0
            .get(name)
            .cloned()
            .ok_or_else(|| Fault::Failed(format!("no prompt {name}")))?;
        for (k, v) in with {
            t = t.replace(&format!("{{{{{k}}}}}"), v);
        }
        Ok(t)
    }
}

/// A model with everything a call of one method on one document needs.
struct Ask<'a> {
    client: &'a Client,
    model: &'a Model,
    prompts: &'a Prompts,
    /// With the model, as the answers are kept: `E@claude`.
    method: &'a str,
    case: &'a str,
}

/// Tokens of a text, on the high side: tables of numbers take one for every three characters.
fn text_tokens(chars: usize) -> u64 {
    chars as u64 / 3 + 1
}

/// By area, but Gemini takes 1100 for an image of any size (measured 28 December 2026).
fn image_tokens(png: &[u8]) -> u64 {
    let (w, h) = png_size(png).unwrap_or((2000, 2000));
    (u64::from(w) * u64::from(h) / 750).max(1100) + 100
}

/// What a proxy may put in front of every request.
const OVERHEAD: u64 = 3000;

impl Ask<'_> {
    /// One question with an answer of a shape; one more try when it cannot be read.
    fn ask<T>(
        &self,
        purpose: &str,
        messages: &[Value],
        tokens: u64,
        shape: (&str, &Value),
        read: impl Fn(&str) -> Result<T, String>,
        notes: &mut Vec<Note>,
    ) -> Result<(T, Raw), Fault> {
        let mut messages = messages.to_vec();
        let mut tokens = tokens + OVERHEAD + text_tokens(shape.1.to_string().len());
        let mut raw = self.send(purpose, &messages, tokens, shape, notes)?;
        for last in [false, true] {
            let error = match read(&raw.content) {
                Ok(x) => return Ok((x, raw)),
                // More of the same would be cut off again.
                Err(_) if raw.finish == "length" => "cut off at the output limit".to_owned(),
                Err(e) if !last => {
                    let text = self
                        .prompts
                        .fill("repair.md", &[("error", &e), ("schema", &shape.1.to_string())])?;
                    tokens += text_tokens(raw.content.len() + text.len());
                    messages.push(json!({"role": "assistant", "content": raw.content}));
                    messages.push(json!({"role": "user", "content": text}));
                    raw = self.send("repair", &messages, tokens, shape, notes)?;
                    continue;
                }
                Err(e) => format!("unreadable after a repair: {e}"),
            };
            return Err(Fault::Failed(error));
        }
        unreachable!("the second pass returns")
    }

    fn send(
        &self,
        purpose: &str,
        messages: &[Value],
        tokens: u64,
        shape: (&str, &Value),
        notes: &mut Vec<Note>,
    ) -> Result<Raw, Fault> {
        let m = self.model;
        let mut body = json!({"model": m.id, "messages": messages, "max_tokens": m.max_output});
        if m.schema {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": shape.0, "strict": true, "schema": shape.1},
            });
        }
        if let Some(e) = &m.effort {
            body["reasoning_effort"] = json!(e);
        }
        if let Some(t) = m.temperature {
            body["temperature"] = json!(t);
        }
        let raw = self.client.ask(&Request {
            method: self.method,
            case: self.case,
            purpose,
            model: &m.id,
            body: &body,
            input_estimate: tokens,
            max_output: m.max_output,
        })?;
        notes.push(Note {
            purpose: purpose.to_owned(),
            request: raw.request.clone(),
            model: raw.model.clone(),
            usage: raw.usage,
            seconds: raw.seconds,
            cost: raw.response.pointer("/usage/cost").and_then(Value::as_f64),
        });
        Ok(raw)
    }

    /// The prompt, and the shape in words where the model takes no schema.
    fn system(&self, prompt: String, schema: &Value) -> String {
        if self.model.schema {
            prompt
        } else {
            format!("{prompt}\nAnswer with one JSON object of exactly this shape and nothing else:\n{schema}")
        }
    }
}

fn image(png: &[u8]) -> Value {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{data}"), "detail": "high"}})
}

fn told(job: &Job) -> String {
    let t = &job.target;
    let mut s = format!(
        "Target part: {}\nTarget package: {} ({} terminals, exposed pad not counted)",
        t.part, t.package_as_printed, t.terminals
    );
    if let Some(c) = &t.package_code {
        s.push_str(&format!("\nPackage code: {c}"));
    }
    s
}

struct Asked2<'a> {
    ask: Ask<'a>,
    prompt: &'a str,
}

impl Prompts {
    /// Prompts of guideline 3 mark what belongs to one question; the shape of their answer follows the category.
    fn shape(&self, name: &str, job: &Job) -> Shape {
        match self.0.get(name) {
            Some(t) if t.contains("<<") => Shape::For(job.asks.clone()),
            _ => Shape::Old,
        }
    }
}

/// A prompt with the blocks between `<<question` and `>>` (lines of their own) that the category asks.
pub fn blocks(text: &str, asks: &[Question]) -> String {
    let mut keep = true;
    let mut out = String::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("<<") {
            keep = asks.iter().any(|a| json!(a) == json!(name));
        } else if line == ">>" {
            keep = true;
        } else if keep {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

impl Asked2<'_> {
    fn shape(&self, job: &Job) -> Shape {
        self.ask.prompts.shape(self.prompt, job)
    }
    /// The conversation up to the answer: also the beginning of a second round.
    fn messages(&self, job: &Job, reading: &Reading) -> Result<(Vec<Value>, u64), Fault> {
        let pins = match &job.sample {
            None => "all of the target package.".to_owned(),
            Some(s) => format!("exactly these numbers and no others: {}.", s.join(", ")),
        };
        let asked: Vec<String> = job
            .asked
            .iter()
            .flat_map(|(q, bases)| {
                bases.iter().map(move |b| {
                    let b = serde_json::to_value(b).unwrap_or_default();
                    format!("{q} ({})", b.as_str().unwrap_or_default())
                })
            })
            .collect();
        // A reader of text does not know what it cannot see: it took a drawn land pattern for not stated.
        let seen = if reading.text.is_some() {
            "You get the text layer of the pages, not their look. What stands in a drawing or picture may be missing \
             from it: a section that is probably drawn on one of these pages is `unsure`, not `not_stated`."
        } else {
            "You get the pages as images."
        };
        let prompt = self.ask.prompts.fill(
            self.prompt,
            &[
                ("target", &told(job)),
                ("seen", seen),
                ("pins", &pins),
                ("asked", &asked.join(", ")),
                ("cells", &job.cells.join("\n")),
                (
                    "code_meanings",
                    &vocab::code_meanings().collect::<Vec<_>>().join(", "),
                ),
                ("traits", &vocab::trait_list()),
            ],
        )?;
        let shape = self.shape(job);
        let prompt = match &shape {
            Shape::Old => prompt,
            Shape::For(asks) => blocks(&prompt, asks),
        };
        let system = self.ask.system(prompt, &shape.schema());
        let mut tokens = text_tokens(system.len());
        let mut content = Vec::new();
        for p in reading.text.iter().flat_map(|t| &t.pages) {
            let t = format!(
                "=== page {} ===\n{}",
                p.number,
                zs_extract::page_rows(p).join("\n")
            );
            tokens += text_tokens(t.len());
            content.push(json!({"type": "text", "text": t}));
        }
        for i in &reading.images {
            tokens += image_tokens(&i.png);
            content.push(json!({"type": "text", "text": format!("=== page {} ===", i.page)}));
            content.push(image(&i.png));
        }
        if content.is_empty() {
            content.push(json!({"type": "text", "text": "There is no document."}));
        }
        Ok((
            vec![
                json!({"role": "system", "content": system}),
                json!({"role": "user", "content": content}),
            ],
            tokens,
        ))
    }
}

impl Extractor for Asked2<'_> {
    fn extract(&self, job: &Job, reading: &Reading, notes: &mut Vec<Note>) -> Result<Answer, Fault> {
        let blank = |t: &PageText| t.pages.iter().all(|p| p.lines.is_empty());
        if reading.text.as_ref().is_some_and(blank) {
            return Ok(Answer::abstain("no text on the pages"));
        }
        let (messages, tokens) = self.messages(job, reading)?;
        let shape = self.shape(job);
        let (mut a, _) = self.ask.ask(
            "extract",
            &messages,
            tokens,
            ("datasheet", &shape.schema()),
            |c| answer::of_model(c, &shape),
            notes,
        )?;
        a.anchor(&job.text);
        Ok(a)
    }
}

/// What came of one method on one document.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub answer: Answer,
    /// The pages the extractor got; empty when it saw no document.
    pub pages_read: Vec<u32>,
    pub calls: Vec<Note>,
    /// Failed rules, before and after the second round.
    pub failed_rules: Vec<usize>,
}

pub struct Runner<'a> {
    pub config: &'a Config,
    pub prompts: &'a Prompts,
    pub cache: &'a Cache,
    /// By endpoint.
    pub clients: BTreeMap<String, Client>,
    /// Takes the place of every method's own model.
    pub model: Option<String>,
}

impl Runner<'_> {
    /// The name answers are kept and reported under.
    pub fn name(&self, method: &str) -> Result<String, String> {
        Ok(match self.config.model_of(method, self.model.as_deref())? {
            Some(m) => format!("{method}@{m}"),
            None => method.to_owned(),
        })
    }

    pub fn answer_path(&self, runs: &std::path::Path, method: &str, case: &str) -> Result<PathBuf, String> {
        Ok(runs.join(self.name(method)?).join(case).join("answer.json"))
    }

    pub fn run(&self, name: &str, job: &Job) -> Result<Outcome, Fault> {
        let m = self.config.method(name).map_err(Fault::Failed)?;
        match m.combine {
            None => self.single(name, m, job),
            Some(Combine::Check) => self.checked(name, m, job),
            Some(how) => {
                let first = self.run(&m.of[0], job)?;
                if how == Combine::Fallback && nothing_open(&first.answer) {
                    return Ok(first);
                }
                let second = self.run(&m.of[1], job)?;
                let answer = if how == Combine::Fallback {
                    fallback(first.answer, second.answer)
                } else {
                    agree(first.answer, second.answer)
                };
                let mut pages_read = first.pages_read;
                pages_read.extend(second.pages_read);
                pages_read.sort_unstable();
                pages_read.dedup();
                let mut calls = first.calls;
                calls.extend(second.calls);
                Ok(Outcome {
                    answer,
                    pages_read,
                    calls,
                    failed_rules: Vec::new(),
                })
            }
        }
    }

    fn ask<'b>(&'b self, model: &str, method: &'b str, case: &'b str) -> Result<Ask<'b>, Fault> {
        let model = self
            .config
            .model
            .get(model)
            .ok_or_else(|| Fault::Failed(format!("no model {model}")))?;
        let client = self
            .clients
            .get(&model.endpoint)
            .ok_or_else(|| Fault::Failed(format!("no client for {}", model.endpoint)))?;
        Ok(Ask {
            client,
            model,
            prompts: self.prompts,
            method,
            case,
        })
    }

    fn model_name(&self, name: &str) -> Result<String, Fault> {
        self.config
            .model_of(name, self.model.as_deref())
            .and_then(|m| m.ok_or_else(|| format!("{name} has no model")))
            .map_err(Fault::Failed)
    }

    fn reader(&self, m: &Method) -> Box<dyn Reader + '_> {
        match m.reader {
            Some(ReaderKind::Text) => Box::new(Text),
            Some(ReaderKind::Images) => Box::new(Images {
                cache: self.cache,
                dpi: m.dpi.unwrap_or(150),
            }),
            _ => Box::new(Nothing),
        }
    }

    fn single(&self, name: &str, m: &Method, job: &Job) -> Result<Outcome, Fault> {
        let full = self.name(name).map_err(Fault::Failed)?;
        let mut calls = Vec::new();
        let (pages, mut answer) = if m.extractor == Some(ExtractorKind::Model) {
            let model = self.model_name(name)?;
            let ask = self.ask(&model, &full, &job.case)?;
            let pages = match (&m.pages, m.reader) {
                (_, Some(ReaderKind::None) | None) => Vec::new(),
                (Some(p), _) => self.choose(&ask, p, job, &mut calls)?,
                (None, _) => all(job),
            };
            let reading = self.reader(m).read(job, &pages).map_err(Fault::Failed)?;
            let prompt = m.prompt.as_deref().unwrap_or_default();
            let a = Asked2 { ask, prompt }.extract(job, &reading, &mut calls)?;
            (pages, a)
        } else {
            let pages = all(job);
            let reading = self.reader(m).read(job, &pages).map_err(Fault::Failed)?;
            let a = Heuristics { cache: self.cache }.extract(job, &reading, &mut calls)?;
            (pages, a)
        };
        answer.only(&job.asks);
        Ok(Outcome {
            answer,
            pages_read: pages,
            calls,
            failed_rules: Vec::new(),
        })
    }

    /// The pages a model gets. Two steps when there are many: it sees all of them small, or a line or two of
    /// each, and names those it needs.
    fn choose(&self, ask: &Ask<'_>, p: &Pages, job: &Job, calls: &mut Vec<Note>) -> Result<Vec<u32>, Fault> {
        let everything = all(job);
        if everything.len() <= p.all_up_to {
            return Ok(everything);
        }
        let what = match p.by {
            PageIndex::Index => "the first lines and the headings of tables",
            PageIndex::Thumbnails => "small images",
        };
        let shape = ask.prompts.shape(&p.prompt, job);
        let schema = shape.pages_schema();
        let prompt = ask.prompts.fill(
            &p.prompt,
            &[
                ("what", what),
                ("count", &everything.len().to_string()),
                ("max", &p.max.to_string()),
                ("target", &told(job)),
            ],
        )?;
        let prompt = match &shape {
            Shape::Old => prompt,
            Shape::For(asks) => blocks(&prompt, asks),
        };
        let system = ask.system(prompt, &schema);
        let mut tokens = text_tokens(system.len());
        let content: Vec<Value> = match p.by {
            PageIndex::Index => {
                let t = index(&job.text, shape != Shape::Old);
                tokens += text_tokens(t.len());
                vec![json!({"type": "text", "text": t})]
            }
            PageIndex::Thumbnails => {
                let small = Images {
                    cache: self.cache,
                    dpi: p.dpi.unwrap_or(50),
                }
                .read(job, &everything)
                .map_err(Fault::Failed)?;
                small
                    .images
                    .iter()
                    .flat_map(|i| {
                        tokens += image_tokens(&i.png);
                        [
                            json!({"type": "text", "text": format!("page {}", i.page)}),
                            image(&i.png),
                        ]
                    })
                    .collect()
            }
        };
        let messages = [
            json!({"role": "system", "content": system}),
            json!({"role": "user", "content": content}),
        ];
        let got = ask.ask(
            "pages",
            &messages,
            tokens,
            ("pages", &schema),
            answer::parse::<SaidPages>,
            calls,
        );
        let lists = match got {
            Ok((l, _)) => l.lists(),
            // The plan goes on with as many pages as may be chosen: the most this method can cost.
            Err(Fault::Missing) if ask.client.planning() => vec![
                everything.iter().copied().take(p.max).collect(),
                vec![],
                vec![],
                vec![],
            ],
            Err(e) => return Err(e),
        };
        Ok(pick(&lists, p.max, everything.len() as u32))
    }

    fn checked(&self, name: &str, m: &Method, job: &Job) -> Result<Outcome, Fault> {
        let base = &m.of[0];
        let b = self.config.method(base).map_err(Fault::Failed)?;
        let full = self.name(name).map_err(Fault::Failed)?;
        let model = self.model_name(name)?;
        let mut first = match self.run(base, job) {
            Ok(x) => x,
            Err(Fault::Missing) => {
                let ask = self.ask(&model, &full, &job.case)?;
                if ask.client.planning() {
                    // A second round of the same size as the first.
                    let n = b
                        .pages
                        .as_ref()
                        .map_or(job.text.pages.len(), |p| p.max.max(p.all_up_to));
                    let pages: Vec<u32> = all(job).into_iter().take(n).collect();
                    let reading = self.reader(b).read(job, &pages).map_err(Fault::Failed)?;
                    let prompt = b.prompt.as_deref().unwrap_or_default();
                    let _ = Asked2 { ask, prompt }.extract(job, &reading, &mut Vec::new());
                }
                return Err(Fault::Missing);
            }
            Err(e) => return Err(e),
        };
        let failed = rules::Rules.check(job, &first.answer);
        first.failed_rules = vec![failed.len()];
        if failed.is_empty() {
            return Ok(first);
        }
        let reading = self
            .reader(b)
            .read(job, &first.pages_read)
            .map_err(Fault::Failed)?;
        let asked = Asked2 {
            ask: self.ask(&model, &full, &job.case)?,
            prompt: b.prompt.as_deref().unwrap_or_default(),
        };
        let (mut messages, mut tokens) = asked.messages(job, &reading)?;
        let before = first
            .calls
            .last()
            .map(|c| c.request.clone())
            .and_then(|r| asked.ask.client.kept(&self.name(base).ok()?, &job.case, &r))
            .ok_or_else(|| Fault::Failed("the first answer is not kept".into()))?;
        let failed = failed.join("\n");
        let again = self
            .prompts
            .fill(m.prompt.as_deref().unwrap_or("check.md"), &[("failed", &failed)])?;
        tokens += text_tokens(before.content.len() + again.len());
        messages.push(json!({"role": "assistant", "content": before.content}));
        messages.push(json!({"role": "user", "content": again}));
        let shape = asked.shape(job);
        let (mut a, _) = asked.ask.ask(
            "check",
            &messages,
            tokens,
            ("datasheet", &shape.schema()),
            |c| answer::of_model(c, &shape),
            &mut first.calls,
        )?;
        a.anchor(&job.text);
        a.only(&job.asks);
        first.failed_rules.push(rules::Rules.check(job, &a).len());
        first.answer = a;
        Ok(first)
    }
}

fn all(job: &Job) -> Vec<u32> {
    job.text.pages.iter().map(|p| p.number).collect()
}

/// The first page of every list, then the second of every list, so that a long list cannot crowd out a
/// short one.
pub fn pick(lists: &[Vec<u32>], max: usize, pages: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..longest {
        for l in lists {
            if let Some(p) = l.get(i)
                && (1..=pages).contains(p)
                && !out.contains(p)
                && out.len() < max
            {
                out.push(*p);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A few lines of every page: its head, and lines that look like titles of what is searched for.
pub fn index(doc: &PageText, newer: bool) -> String {
    const HEAD: usize = 6;
    const MORE: usize = 6;
    // Of guideline 3. The old list stays: its text is part of kept requests.
    const MORE_WORDS: [&str; 12] = [
        "part number",
        "how to",
        "series",
        "circuit",
        "contact",
        "mounting",
        "panel",
        "material",
        "mechanical",
        "force",
        "torque",
        "thread",
    ];
    const WORDS: [&str; 22] = [
        "pin",
        "ball",
        "terminal",
        "package",
        "outline",
        "dimension",
        "land pattern",
        "footprint",
        "solder",
        "rating",
        "maximum",
        "recommended",
        "operating",
        "characteristics",
        "order",
        "引脚",
        "管脚",
        "封装",
        "极限",
        "订购",
        "推荐",
        "尺寸",
    ];
    let mut out = String::new();
    for p in &doc.pages {
        let rows: Vec<String> = zs_extract::page_rows(p)
            .into_iter()
            .map(|r| r.chars().take(100).collect())
            .collect();
        out.push_str(&format!("=== page {} ({} lines)\n", p.number, rows.len()));
        let mut more = 0;
        for (i, r) in rows.iter().enumerate() {
            let low = r.to_lowercase();
            // Titles are short; running text that names a pin is not what is looked for.
            let title = r.chars().count() < 70
                && (WORDS.iter().any(|w| low.contains(w))
                    || newer && MORE_WORDS.iter().any(|w| low.contains(w)));
            if i < HEAD || title && more < MORE {
                more += usize::from(i >= HEAD);
                out.push_str(r);
                out.push('\n');
            }
        }
    }
    out
}

fn nothing_open(a: &Answer) -> bool {
    a.pins.closed()
        && a.package.delivered()
        && a.dimensions.delivered()
        && a.land_pattern.delivered()
        && a.ratings.closed()
        && a.ordering.delivered()
        && a.table.closed()
        && a.codes.closed()
        && a.contacts.closed()
        && a.mechanical.closed()
}

/// Section by section: what the first does not deliver in full comes from the second.
pub fn fallback(a: Answer, b: Answer) -> Answer {
    fn f<T>(a: Field<T>, b: Field<T>) -> Field<T> {
        // Half an answer is still more than none.
        if a.delivered() || b.rows().is_none() { a } else { b }
    }
    Answer {
        pages: f(a.pages, b.pages),
        pins: f(a.pins, b.pins),
        package: f(a.package, b.package),
        dimensions: f(a.dimensions, b.dimensions),
        land_pattern: f(a.land_pattern, b.land_pattern),
        ratings: f(a.ratings, b.ratings),
        ordering: f(a.ordering, b.ordering),
        table: f(a.table, b.table),
        codes: f(a.codes, b.codes),
        contacts: f(a.contacts, b.contacts),
        mechanical: f(a.mechanical, b.mechanical),
        roles: f(a.roles, b.roles),
    }
}

/// Only sections both deliver and that say the same; the rest waits for a review.
pub fn agree(a: Answer, b: Answer) -> Answer {
    let mut out = Answer::abstain("review: the two methods do not agree");
    for name in ["pins", "dimensions", "land_pattern", "ratings", "ordering"] {
        if !same_section(name, &a, &b) {
            continue;
        }
        match name {
            "pins" => out.pins = b.pins.clone(),
            "dimensions" => out.dimensions = b.dimensions.clone(),
            "land_pattern" => out.land_pattern = b.land_pattern.clone(),
            "ratings" => out.ratings = b.ratings.clone(),
            _ => out.ordering = b.ordering.clone(),
        }
    }
    // No heuristic looks for these, so no two methods can agree on them yet; what is not asked stays marked.
    macro_rules! unasked {
        ($($f:ident),*) => {$(
            if b.$f.closed() && !b.$f.delivered() {
                out.$f = b.$f.clone();
            }
        )*};
    }
    unasked!(pins, ratings, table, codes, contacts, mechanical, roles);
    out.pages = b.pages;
    out
}
