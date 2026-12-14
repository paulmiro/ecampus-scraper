use anyhow::{Context, Result};
use reqwest::Client;
use scraper::{ElementRef, Html};
use std::collections::HashMap;
use std::path::Path;
use url::Url;

use crate::ecampus::base_url;
use crate::scraper::markdown::{ASSETS_DIR, Images, download_images, html_to_markdown};
use crate::scraper::scrapeables::request::request_page_with_url;
use crate::utils::selector;

/// Whether `url` is one of the pages of a test that only show it: its start page, its info
/// page, and its results. Everything else, like the test player, could start or change a
/// test run, which may be graded, so it is never opened.
fn is_read_only(url: &Url) -> bool {
    if url.host_str() != base_url().ok().as_ref().and_then(Url::host_str) {
        return false;
    }
    let query = |name: &str| {
        url.query_pairs()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
            .collect::<Vec<_>>()
    };
    let cmd = query("cmd");
    let cmd = match cmd.as_slice() {
        [] => None,
        [cmd] => Some(cmd.as_str()),
        _ => return false,
    };
    if !query("fallbackCmd").is_empty() {
        return false;
    }

    match query("cmdClass").as_slice() {
        [class] => match class.to_lowercase().as_str() {
            "iltestscreengui" => cmd == Some("testScreen"),
            "ilobjtestgui" => cmd == Some("infoScreen"),
            "iltestevaluationgui" => matches!(cmd, None | Some("outUserPassDetails")),
            _ => false,
        },
        [] => {
            cmd.is_none()
                && (url.path().starts_with("/go/tst/") || url.path().starts_with("/goto.php/tst/"))
        }
        _ => false,
    }
}

/// Requests `url`, which has to be a page that only shows the test, see [`is_read_only`].
async fn read_only_page(client: &Client, url: &Url) -> Result<String> {
    if !is_read_only(url) {
        anyhow::bail!(
            "Refusing to open {}, as it could start or change a test run",
            url
        );
    }
    let (final_url, text) = request_page_with_url(url.as_str(), client).await?;
    if !is_read_only(&final_url) {
        anyhow::bail!(
            "Opening the test led to {}, which is not a results page",
            final_url
        );
    }
    Ok(text)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Question {
    id: String,
    position: u32,
    title: String,
    kind: String,
    max_points: Option<String>,
    /// The question in markdown, or for unknown question types, everything shown for it
    text: String,
    options: Vec<ChoiceOption>,
    /// Answers to an input field that were marked as correct
    accepted: Vec<String>,
    /// Whether the question has an input field, like numeric questions
    has_input: bool,
    /// Further sections, like a sample solution, with their labels
    sections: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChoiceOption {
    text: String,
    /// Derived from whether the option was selected and whether that was right
    correct: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestFile {
    Written,
    Unchanged,
    /// No run of the test has been finished, so its questions cannot be read
    NoResults,
}

/// Saves the questions of the test at `url` with their correct answers, as far as its results
/// show them, to the file `name` in `dir`.
pub(crate) async fn save_test(
    client: &Client,
    url: &Url,
    dir: &Path,
    name: &str,
) -> Result<TestFile> {
    let base = base_url()?;
    let page = read_only_page(client, url).await?;
    let Some(results) = results_link(&page, &base) else {
        return Ok(TestFile::NoResults);
    };
    let overview = read_only_page(client, &results).await?;

    let mut passes = Vec::new();
    for (pass, details) in pass_links(&overview, &base) {
        let page = read_only_page(client, &details).await?;
        let (questions, images) = parse_questions(&page)?;
        passes.push((pass, questions, images));
    }
    if passes.iter().all(|(_, questions, _)| questions.is_empty()) {
        return Ok(TestFile::NoResults);
    }

    let images: Images = passes
        .iter()
        .flat_map(|(_, _, images)| images.iter().cloned())
        .collect();
    download_images(client, &images, &dir.join(ASSETS_DIR)).await?;

    let passes: Vec<(u32, Vec<Question>)> = passes
        .into_iter()
        .map(|(pass, questions, _)| (pass, questions))
        .collect();
    let markdown = render(&passes);

    let file = dir.join(name);
    if std::fs::read_to_string(&file).is_ok_and(|existing| existing == markdown) {
        return Ok(TestFile::Unchanged);
    }
    std::fs::write(&file, &markdown)
        .with_context(|| format!("Could not write {}", file.display()))?;
    Ok(TestFile::Written)
}

/// The link of the results tab on a page of the test.
fn results_link(page: &str, base: &Url) -> Option<Url> {
    let document = Html::parse_document(page);
    let links = selector("a[href]").ok()?;
    document
        .select(&links)
        .filter_map(|link| base.join(link.value().attr("href")?).ok())
        .find(|url| {
            url.query_pairs().any(|(key, value)| {
                key == "cmdClass" && value.eq_ignore_ascii_case("ilTestEvaluationGUI")
            }) && !url.query_pairs().any(|(key, _)| key == "cmd")
        })
}

/// The number and detailed results link of each finished test run.
fn pass_links(page: &str, base: &Url) -> Vec<(u32, Url)> {
    let document = Html::parse_document(page);
    let Ok(links) = selector("a[href]") else {
        return Vec::new();
    };
    let mut passes: Vec<(u32, Url)> = document
        .select(&links)
        .filter_map(|link| base.join(link.value().attr("href")?).ok())
        .filter(|url| {
            url.query_pairs()
                .any(|(key, value)| key == "cmd" && value == "outUserPassDetails")
        })
        .filter_map(|url| {
            let pass: u32 = url
                .query_pairs()
                .find(|(key, _)| key == "pass")?
                .1
                .parse()
                .ok()?;
            Some((pass.saturating_add(1), url))
        })
        .collect();
    passes.sort_by_key(|(pass, _)| *pass);
    passes.dedup_by_key(|(pass, _)| *pass);
    passes
}

/// The questions on the detailed results page of a test run, ordered by their position.
fn parse_questions(page: &str) -> Result<(Vec<Question>, Images)> {
    let document = Html::parse_document(page);
    let rows = selector(".il-table-presentation-row")?;
    let headline = selector("h4.il-table-presentation-row-header-headline")?;
    let property =
        selector(".il-table-presentation-row-expanded .il-listing-characteristic-value-row")?;
    let label = selector(".il-listing-characteristic-value-label")?;
    let value = selector(".il-listing-characteristic-value-item")?;
    let list = selector(".il-table-presentation-row-expanded dl")?;

    let mut questions = Vec::new();
    let mut images = Vec::new();
    for row in document.select(&rows) {
        let properties: HashMap<String, String> = row
            .select(&property)
            .filter_map(|property| {
                Some((
                    element_text(property.select(&label).next()?),
                    element_text(property.select(&value).next()?),
                ))
            })
            .collect();
        let Some(id) = properties.get("Fragen-ID").cloned() else {
            continue;
        };

        let mut question = Question {
            id,
            position: properties
                .get("Position")
                .and_then(|position| position.parse().ok())
                .unwrap_or(u32::MAX),
            title: row
                .select(&headline)
                .next()
                .map(element_text)
                .unwrap_or_default(),
            kind: properties.get("Fragetyp").cloned().unwrap_or_default(),
            // e.g. "0/3 (0%)"
            max_points: properties.get("Punkte").and_then(|points| {
                let (_, max) = points.split_once('/')?;
                Some(max.split_whitespace().next()?.to_string())
            }),
            ..Question::default()
        };

        for dl in row.select(&list) {
            let mut label = String::new();
            for child in dl.children().filter_map(ElementRef::wrap) {
                match child.value().name() {
                    "dt" => label = element_text(child),
                    "dd" if question.text.is_empty() => {
                        parse_answer(child, &mut question, &mut images)?;
                    }
                    "dd" => {
                        let markdown = html_to_markdown(&child.inner_html())?;
                        images.extend(markdown.images);
                        let label = label.trim_end_matches(':').to_string();
                        question.sections.push((label, markdown.text));
                    }
                    _ => {}
                }
            }
        }
        questions.push(question);
    }

    questions.sort_by_key(|question| question.position);
    Ok((questions, images))
}

/// Reads the question and the answers given from the section that shows both.
fn parse_answer(dd: ElementRef, question: &mut Question, images: &mut Images) -> Result<()> {
    let title = selector(".ilc_qtitle_Title")?;
    let answer = selector(".ilc_qanswer_Answer")?;
    let answer_text = selector(".answertext")?;
    let input = selector(".solutionbox")?;
    let image = selector("img")?;

    let mut markdown = |html: &str| -> Result<String> {
        let markdown = html_to_markdown(html)?;
        images.extend(markdown.images);
        Ok(markdown.text)
    };

    let Some(title) = dd.select(&title).next() else {
        // an unknown kind of question, which is shown as it is
        question.text = markdown(&dd.inner_html())?;
        return Ok(());
    };
    question.text = markdown(&title.inner_html())?;

    for answer in dd.select(&answer) {
        let sources: Vec<&str> = answer
            .select(&image)
            .filter_map(|image| image.value().attr("src"))
            .collect();
        let marked = if sources.iter().any(|src| src.ends_with("icon_ok.svg")) {
            Some(true)
        } else if sources.iter().any(|src| src.ends_with("icon_not_ok.svg")) {
            Some(false)
        } else {
            None
        };
        let selected = if sources.iter().any(|src| src.contains("unchecked")) {
            Some(false)
        } else if sources.iter().any(|src| src.contains("checked")) {
            Some(true)
        } else {
            None
        };

        if let Some(input) = answer.select(&input).next() {
            question.has_input = true;
            let value = element_text(input);
            if marked == Some(true) && !value.is_empty() {
                question.accepted.push(value);
            }
        } else if let Some(text) = answer.select(&answer_text).next() {
            let text = markdown(&text.inner_html())?;
            question.options.push(ChoiceOption {
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                // an option is correct if selecting it was right, or not selecting it was wrong
                correct: marked
                    .zip(selected)
                    .map(|(marked, selected)| marked == selected),
            });
        }
    }
    Ok(())
}

fn element_text(element: ElementRef) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The questions of all runs. Runs with different questions are shown separately, each
/// question with everything that is known about it from all runs.
fn render(passes: &[(u32, Vec<Question>)]) -> String {
    let mut known: HashMap<&str, Question> = HashMap::new();
    for (_, questions) in passes {
        for question in questions {
            let entry = known
                .entry(question.id.as_str())
                .or_insert_with(|| question.clone());
            for value in &question.accepted {
                if !entry.accepted.contains(value) {
                    entry.accepted.push(value.clone());
                }
            }
            if entry.options.iter().any(|option| option.correct.is_none()) {
                entry.options = question.options.clone();
            }
        }
    }

    // runs with the same questions in the same order are shown once
    let mut groups: Vec<(Vec<u32>, Vec<&str>)> = Vec::new();
    for (pass, questions) in passes {
        let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
        if ids.is_empty() {
            continue;
        }
        match groups.iter_mut().find(|(_, group)| *group == ids) {
            Some((group_passes, _)) => group_passes.push(*pass),
            None => groups.push((vec![*pass], ids)),
        }
    }

    let mut out = Vec::new();
    for (group_passes, ids) in &groups {
        if groups.len() > 1 {
            let passes: Vec<String> = group_passes.iter().map(u32::to_string).collect();
            let label = if passes.len() > 1 { "Runs" } else { "Run" };
            out.push(format!("# {} {}", label, passes.join(", ")));
        }
        for question in ids.iter().filter_map(|id| known.get(id)) {
            out.push(render_question(question));
        }
    }
    format!("{}\n", out.join("\n\n"))
}

fn render_question(question: &Question) -> String {
    let mut parts = vec![format!("## {}", question.title)];

    let points = match question.max_points.as_deref() {
        Some("1") => Some("1 point".to_string()),
        Some(points) => Some(format!("{} points", points)),
        None => None,
    };
    let info: Vec<String> = [Some(question.kind.clone()), points]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect();
    if !info.is_empty() {
        parts.push(format!("*{}*", info.join(" · ")));
    }
    if !question.text.is_empty() {
        parts.push(question.text.clone());
    }

    if !question.options.is_empty() {
        let options: Vec<String> = question
            .options
            .iter()
            .map(|option| match option.correct {
                Some(true) => format!("- {} ✓", option.text),
                _ => format!("- {}", option.text),
            })
            .collect();
        parts.push(options.join("\n"));
    }
    if question.has_input {
        parts.push(if question.accepted.is_empty() {
            "Answer: unknown, as no run answered it correctly".to_string()
        } else {
            format!("Answer: {}", question.accepted.join(", "))
        });
    }

    for (label, text) in &question.sections {
        parts.push(format!("**{}**\n\n{}", label, text));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        base_url().unwrap().join(text).unwrap()
    }

    #[test]
    fn opens_only_pages_that_show_the_test() {
        for allowed in [
            "go/tst/4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:165&cmdClass=ilTestScreenGUI&cmd=testScreen&ref_id=4262217&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx&cmdClass=ilObjTestGUI&cmd=infoScreen&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:161:ly:150&cmdClass=ilTestEvaluationGUI&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:161:ly:150&cmdClass=ilTestEvaluationGUI&cmd=outUserPassDetails&ref_id=4262220&active_id=1&pass=0",
        ] {
            assert!(is_read_only(&url(allowed)), "{}", allowed);
        }

        for refused in [
            // starting, answering and finishing a test run
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:15q&cmdClass=ilTestPlayerFixedQuestionSetGUI&cmd=initTest&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:15q&cmdClass=ilTestPlayerFixedQuestionSetGUI&cmd=showQuestion&ref_id=4262220&sequence=1&active_id=1",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:15q&cmdClass=ilTestPlayerFixedQuestionSetGUI&cmd=post&fallbackCmd=autosaveOnTimeLimit&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:15q:16e&cmdClass=ilTestSubmissionReviewGUI&cmd=show&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdNode=zj:sx:15q&cmdClass=ilTestPlayerFixedQuestionSetGUI&cmd=finishTest&ref_id=4262220&reviewed=1&finalization_confirmed=confirmed",
            // other commands of allowed pages, and ways to sneak them in
            "ilias.php?baseClass=ilrepositorygui&cmdClass=ilTestScreenGUI&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdClass=ilTestEvaluationGUI&fallbackCmd=finishTest&ref_id=4262220",
            "ilias.php?baseClass=ilrepositorygui&cmdClass=ilTestEvaluationGUI&cmd=outUserPassDetails&cmd=finishTest",
            "ilias.php?baseClass=ilrepositorygui&cmdClass=ilTestEvaluationGUI&cmdClass=ilTestPlayerFixedQuestionSetGUI",
            "go/tst/4262220?cmd=initTest",
            "https://example.org/go/tst/4262220",
        ] {
            assert!(!is_read_only(&url(refused)), "{}", refused);
        }
    }

    const DETAILS: &str = r##"<div class="il-table-presentation-data">
        <div class="il-table-presentation-row row collapsed">
          <h4 class="il-table-presentation-row-header-headline"><img src="x/icon_not_ok.svg" alt="falsch"/> Horizontkoordinaten </h4>
          <div class="il-table-presentation-row-expanded">
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Position</div><div class="il-listing-characteristic-value-item">1</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Fragen-ID</div><div class="il-listing-characteristic-value-item">11</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Fragetyp</div><div class="il-listing-characteristic-value-item">Single Choice</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Punkte</div><div class="il-listing-characteristic-value-item">0/1 (0%)</div></div>
            <dl><dt>Frage und Ihre Antwort:</dt><dd>
              <a class="small" id="ilPageShowAdvContent" href="#"><span>Vertiefungswissen anzeigen</span></a>
              <div class="ilc_question_SingleChoice"><div class="ilc_qtitle_Title"><p>Im <em>Horizontsystem</em> wird</p></div>
              <div class="ilc_qanswer_Answer"><div><img src="x/radiobutton_checked.png" class="ilc_solution_image"/></div>
                <div><span class="answertext">Zenit und Nadir</span><img src="x/icon_not_ok.svg"/></div></div>
              <div class="ilc_qanswer_Answer"><div><img src="x/radiobutton_unchecked.png" class="ilc_solution_image"/></div>
                <div><span class="answertext">Azimut und Elevation</span><img src="x/icon_not_ok.svg"/></div></div>
              <div class="ilc_qanswer_Answer"><div><img src="x/radiobutton_unchecked.png" class="ilc_solution_image"/></div>
                <div><span class="answertext">Aberration</span><img src="x/icon_ok.svg"/></div></div>
              </div></dd>
              <dt>Musterlösung:</dt><dd><p>Azimut und Elevation</p></dd></dl>
          </div>
        </div>
        <div class="il-table-presentation-row row collapsed">
          <h4 class="il-table-presentation-row-header-headline">Sonne</h4>
          <div class="il-table-presentation-row-expanded">
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Position</div><div class="il-listing-characteristic-value-item">2</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Fragen-ID</div><div class="il-listing-characteristic-value-item">12</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Fragetyp</div><div class="il-listing-characteristic-value-item">Numerische Antwort</div></div>
            <div class="il-listing-characteristic-value-row"><div class="il-listing-characteristic-value-label">Punkte</div><div class="il-listing-characteristic-value-item">3/3 (100%)</div></div>
            <dl><dt>Frage und Ihre Antwort:</dt><dd><div class="ilc_question_Numeric">
              <div class="ilc_qtitle_Title"><p>Winkel bei 1 AE = 1.49 · 10<sup>11</sup> m?</p></div>
              <div class="ilc_qanswer_Answer"><span class="ilc_qinput_TextInput solutionbox"> 32.3 </span><img src="x/icon_ok.svg"/></div>
            </div></dd></dl>
          </div>
        </div></div>"##;

    #[test]
    fn parses_questions_and_derives_correct_answers() {
        let (questions, images) = parse_questions(DETAILS).unwrap();
        assert!(images.is_empty());
        assert_eq!(questions.len(), 2);

        let choice = questions.first().unwrap();
        assert_eq!(
            (
                choice.id.as_str(),
                choice.title.as_str(),
                choice.text.as_str()
            ),
            ("11", "Horizontkoordinaten", "Im *Horizontsystem* wird")
        );
        assert_eq!(
            choice
                .options
                .iter()
                .map(|option| (option.text.as_str(), option.correct))
                .collect::<Vec<_>>(),
            vec![
                ("Zenit und Nadir", Some(false)),
                ("Azimut und Elevation", Some(true)),
                ("Aberration", Some(false)),
            ]
        );

        let numeric = questions.get(1).unwrap();
        assert_eq!(numeric.accepted, vec!["32.3".to_string()]);
        assert_eq!(numeric.max_points.as_deref(), Some("3"));
    }

    #[test]
    fn renders_questions_once_and_merges_runs() {
        let (questions, _) = parse_questions(DETAILS).unwrap();
        let mut unanswered = questions.clone();
        if let Some(numeric) = unanswered.get_mut(1) {
            numeric.accepted.clear();
        }

        let expected = "## Horizontkoordinaten\n\n\
            *Single Choice · 1 point*\n\n\
            Im *Horizontsystem* wird\n\n\
            - Zenit und Nadir\n- Azimut und Elevation ✓\n- Aberration\n\n\
            **Musterlösung**\n\nAzimut und Elevation\n\n\
            ## Sonne\n\n\
            *Numerische Antwort · 3 points*\n\n\
            Winkel bei 1 AE = 1.49 · 10<sup>11</sup> m?\n\n\
            Answer: 32.3\n";
        assert_eq!(
            render(&[(1, unanswered.clone()), (2, questions.clone())]),
            expected
        );

        // runs with other questions are shown separately
        let other: Vec<Question> = questions.iter().skip(1).cloned().collect();
        let rendered = render(&[(1, questions.clone()), (2, other), (3, unanswered)]);
        assert!(rendered.starts_with("# Runs 1, 3\n\n## Horizontkoordinaten"));
        assert!(rendered.contains("\n\n# Run 2\n\n## Sonne"));
        assert!(!rendered.contains("unknown"));
    }

    #[test]
    fn finds_results_and_runs() {
        let base = base_url().unwrap();
        let page = r#"<ul><li id="tab_info"><a href="ilias.php?cmdClass=ilObjTestGUI&amp;cmd=infoScreen&amp;ref_id=5">Info</a></li>
            <li id="tab_results"><a href="ilias.php?cmdNode=zj:sx:161&amp;cmdClass=ilTestEvaluationGUI&amp;ref_id=5">Ergebnisse</a></li></ul>"#;
        assert_eq!(
            results_link(page, &base).unwrap().as_str(),
            "https://ecampus.uni-bonn.de/ilias.php?cmdNode=zj:sx:161&cmdClass=ilTestEvaluationGUI&ref_id=5"
        );
        assert_eq!(results_link("<a href=\"x\">x</a>", &base), None);

        let overview = r#"<table><tr><td><a href="ilias.php?cmdClass=ilTestEvaluationGUI&amp;cmd=outUserPassDetails&amp;ref_id=5&amp;pass=1">Details</a></td></tr>
            <tr><td><a href="ilias.php?cmdClass=ilTestEvaluationGUI&amp;cmd=outUserPassDetails&amp;ref_id=5&amp;pass=0">Details</a></td></tr></table>"#;
        assert_eq!(
            pass_links(overview, &base)
                .iter()
                .map(|(pass, _)| *pass)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
    }
}
