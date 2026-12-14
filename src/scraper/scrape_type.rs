use colored::Color;
use url::Url;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ScrapeType {
    Folder,
    Forum,
    ForumThread,
    MediaLibrary,
    Link,
    LinkLibrary,
    Submissions,
    Submission,
    File,
    Video,
    Calender,
    Description,
    /// A test, of which the questions and answers are saved once it has results
    Test,
    Ignore,
}

impl ScrapeType {
    pub fn get_color(&self) -> Color {
        match self {
            ScrapeType::Folder => Color::Blue,
            ScrapeType::Forum => Color::Yellow,
            ScrapeType::ForumThread => Color::Yellow,
            ScrapeType::MediaLibrary => Color::Magenta,
            ScrapeType::Link => Color::Green,
            ScrapeType::LinkLibrary => Color::Blue,
            ScrapeType::Submissions => Color::Cyan,
            ScrapeType::Submission => Color::Cyan,
            ScrapeType::File => Color::Green,
            ScrapeType::Video => Color::Red,
            ScrapeType::Calender => Color::Green,
            ScrapeType::Description => Color::Green,
            ScrapeType::Test => Color::Yellow,
            ScrapeType::Ignore => Color::Green,
        }
    }

    /// `target` is the part of the url after the goto prefix, starting with the object type.
    fn handle_goto(url_string: &str, target: &str) -> ScrapeType {
        let goto = target.split('/').next().unwrap_or_default();

        match goto {
            // groups and courses are containers like folders
            "fold" | "grp" | "crs" => ScrapeType::Folder,
            "frm" => ScrapeType::Forum,
            "exc" => ScrapeType::Submissions,
            "book" => ScrapeType::Calender,
            "tst" => ScrapeType::Test,
            "svy" => ScrapeType::Ignore, // Survey Block
            _ => {
                eprintln!(
                    "Skipping unsupported eCampus object type {:?}: {}",
                    goto, url_string
                );
                ScrapeType::Ignore
            }
        }
    }

    fn handle_cmd(cmd: &str) -> ScrapeType {
        match cmd {
            "forward" => ScrapeType::MediaLibrary,
            "sendfile" => ScrapeType::File,
            "downloadFile" => ScrapeType::File, // In Submission Uploads,
            "download" => ScrapeType::File,     // From direct download videos in MediaLibrary
            "calldirectlink" => ScrapeType::Link,
            "callLink" => ScrapeType::Link,
            "streamVideo" => ScrapeType::Video,
            "testScreen" => ScrapeType::Test,
            _ => ScrapeType::LinkLibrary,
        }
    }

    pub fn from_url(url: &Url) -> ScrapeType {
        let url_string = url.as_str();
        // "/go/" is the short permalink form, e.g. /go/fold/123
        for prefix in ["/goto.php/", "/go/"] {
            if let Some((_, target)) = url_string.split_once(prefix) {
                return Self::handle_goto(url_string, target);
            }
        }

        let cmd_pair = url.query_pairs().find(|(key, _)| key == "cmd");
        if let Some((_, cmd)) = cmd_pair {
            return Self::handle_cmd(cmd.as_ref());
        }

        let ass_id_pair = url.query_pairs().find(|(key, _)| key == "ass_id");
        if ass_id_pair.is_some() {
            return ScrapeType::Submission;
        }

        ScrapeType::Ignore
    }
}
