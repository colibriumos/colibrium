//! Looks through the community's packages, the AUR. Arch Linux does not
//! check these: each is a recipe a member of the community wrote, built on
//! the computer that installs it. What the person types is sent to
//! aur.archlinux.org, so an app needs the person's leave to search here.
//! Only the desktop's agent asks, since it is the one part with the network.
use crate::packages;
use gtk::{gio, glib};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit6::soup::{self, prelude::*};

/// Where the community's packages are listed.
pub const SITE: &str = "aur.archlinux.org";

/// The most one search gives back.
pub const MOST: usize = 30;

/// The longest answer read from the site. Its fullest is a few megabytes.
const LARGEST: usize = 16 * 1024 * 1024;

/// The largest recipe fetched. Most are a few kilobytes.
const RECIPE: usize = 8 * 1024 * 1024;

/// Why a search gave nothing, in words for the person.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// The word asked for is in more packages than the site will list.
    TooMany,
    Said(String),
}

impl Trouble {
    pub fn words(self) -> String {
        match self {
            Trouble::TooMany => {
                "Too many community packages match. Type more of the name.".to_owned()
            }
            Trouble::Said(why) => why,
        }
    }
}

/// The words of a search, in small letters.
fn words(query: &str) -> Vec<String> {
    let words = query.split_whitespace().map(str::to_lowercase);
    words.map(|word| word.chars().take(50).collect()).collect()
}

/// The words worth sending, the longest first. The site looks for one piece
/// of text, so one word is sent and the rest are matched here.
fn asked(query: &str) -> Vec<String> {
    let mut long: Vec<String> = words(query)
        .into_iter()
        .filter(|word| word.chars().count() >= 2)
        .collect();
    long.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    long.dedup();
    long
}

/// A word made safe to put in an address.
fn coded(word: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_');
    let coded = word.bytes().map(|b| {
        if plain(b) {
            (b as char).to_string()
        } else {
            format!("%{b:02X}")
        }
    });
    coded.collect()
}

/// The address that lists every package with this word in its name or description.
fn address(word: &str) -> String {
    format!("https://{SITE}/rpc/v5/search/{}?by=name-desc", coded(word))
}

/// What the site says of one package, for the card that asks to install it.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub name: String,
    /// The recipe it is built from, which may make several packages.
    pub base: String,
    pub about: String,
    pub maintainer: Option<String>,
    pub votes: u64,
    /// When it was first added, in seconds since 1970.
    pub added: Option<u64>,
    /// Whether someone marked it as out of date.
    pub flagged: bool,
}

/// Reads the site's answer about one package.
pub fn facts(body: &str, name: &str) -> Result<Facts, String> {
    let unread = || format!("{SITE} gave an answer the desktop could not read.");
    let answer: Value = serde_json::from_str(body).map_err(|_| unread())?;
    let rows = answer["results"].as_array().ok_or_else(unread)?;
    let row = rows.iter().find(|row| row["Name"] == name);
    let row = row.ok_or_else(|| format!("{name} is not among the community's packages."))?;
    let text = |value: &Value, most: usize| -> String {
        value.as_str().unwrap_or("").chars().take(most).collect()
    };
    let base = text(&row["PackageBase"], 128);
    if !packages::named(&base) {
        return Err(unread());
    }
    // A name is shown on the card that asks for the password, so only plain letters are kept.
    let plain = |c: &char| c.is_ascii_alphanumeric() || "-_. ".contains(*c);
    let maintainer: String = text(&row["Maintainer"], 80).chars().filter(plain).collect();
    Ok(Facts {
        name: name.to_owned(),
        base,
        about: text(&row["Description"], 300),
        maintainer: Some(maintainer).filter(|name| !name.is_empty()),
        votes: row["NumVotes"].as_u64().unwrap_or(0),
        added: row["FirstSubmitted"].as_u64(),
        flagged: row["OutOfDate"].as_u64().is_some(),
    })
}

/// Reads the site's answer and keeps the packages that have every word of
/// the search, the likeliest first: a name that is the search itself, then
/// a name that starts with it, then by how many people voted for it.
pub fn found(body: &str, query: &str) -> Result<Value, Trouble> {
    let unread = || Trouble::Said(format!("{SITE} gave an answer the desktop could not read."));
    let answer: Value = serde_json::from_str(body).map_err(|_| unread())?;
    if answer["type"] == "error" {
        return Err(match answer["error"].as_str().unwrap_or("") {
            said if said.starts_with("Too many") => Trouble::TooMany,
            said => Trouble::Said(format!("{SITE} would not search: {said}")),
        });
    }
    let (words, text) = (words(query), |value: &Value, most: usize| -> String {
        value.as_str().unwrap_or("").chars().take(most).collect()
    });
    let joined = words.join("-");
    let mut rows: Vec<(u8, u64, Value)> = Vec::new();
    for row in answer["results"].as_array().ok_or_else(unread)? {
        let name = row["Name"].as_str().unwrap_or("");
        let about = text(&row["Description"], 300);
        let all = format!("{name} {}", about.to_lowercase());
        if !packages::named(name) || !words.iter().all(|word| all.contains(word.as_str())) {
            continue;
        }
        let rank = match name {
            name if name == joined => 0,
            name if name.starts_with(&joined) => 1,
            name if words.iter().all(|word| name.contains(word.as_str())) => 2,
            _ => 3,
        };
        let votes = row["NumVotes"].as_u64().unwrap_or(0);
        let maintainer = Some(text(&row["Maintainer"], 80)).filter(|name| !name.is_empty());
        rows.push((
            rank,
            votes,
            json!({
                "package": name,
                "name": name,
                "about": about,
                "version": text(&row["Version"], 80),
                "community": true,
                "maintainer": maintainer,
                "votes": votes,
                // Seconds since 1970, as the site gives them.
                "added": row["FirstSubmitted"].as_u64(),
                "changed": row["LastModified"].as_u64(),
                "flagged": row["OutOfDate"].as_u64(),
                "site": text(&row["URL"], 300),
                "page": format!("https://{SITE}/packages/{name}"),
            }),
        ));
    }
    rows.sort_by_key(|a| (a.0, std::cmp::Reverse(a.1)));
    Ok(rows.into_iter().take(MOST).map(|(_, _, row)| row).collect())
}

/// The way to the site, and its last few answers. A word asked again
/// within ten minutes is answered from here, so adding a word to a search
/// is quick and sends nothing more.
pub struct Seeker {
    session: soup::Session,
    kept: RefCell<Vec<(String, Instant, Rc<str>)>>,
}

/// How many answers are kept, and for how long.
const KEPT: usize = 6;
const FRESH: Duration = Duration::from_secs(600);

pub fn seeker() -> Seeker {
    let session = soup::Session::new();
    session.set_timeout(10);
    // Names the program and nothing about the person or the computer.
    session.set_user_agent("colibrium-software");
    Seeker {
        session,
        kept: RefCell::new(Vec::new()),
    }
}

impl Seeker {
    fn kept(&self, word: &str) -> Option<Rc<str>> {
        let mut kept = self.kept.borrow_mut();
        kept.retain(|(_, since, _)| since.elapsed() < FRESH);
        let found = kept.iter().find(|(known, ..)| known == word);
        found.map(|(.., body)| body.clone())
    }

    fn keep(&self, word: &str, body: Rc<str>) {
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((word.to_owned(), Instant::now(), body));
    }

    /// Fetches an address on the site, if what comes is no longer than `most`.
    async fn get(&self, address: &str, most: usize) -> Option<glib::Bytes> {
        let message = soup::Message::new("GET", address).ok()?;
        let body = self
            .session
            .send_and_read_future(&message, glib::Priority::DEFAULT)
            .await;
        let body = body.ok()?;
        (message.status() == soup::Status::Ok && body.len() <= most).then_some(body)
    }

    /// Asks the site for the packages that have this word.
    async fn ask(&self, word: &str) -> Result<Rc<str>, Trouble> {
        if let Some(body) = self.kept(word) {
            return Ok(body);
        }
        let away = || Trouble::Said(away());
        let body = self.get(&address(word), LARGEST).await.ok_or_else(away)?;
        let body: Rc<str> = String::from_utf8(body.to_vec()).map_err(|_| away())?.into();
        self.keep(word, body.clone());
        Ok(body)
    }

    /// Asks the site about one package. This is asked anew each time, since
    /// it is what the person is told before they install.
    pub async fn facts(&self, name: &str) -> Result<Facts, String> {
        let address = format!("https://{SITE}/rpc/v5/info?arg%5B%5D={}", coded(name));
        let body = self.get(&address, LARGEST).await.ok_or_else(away)?;
        facts(&String::from_utf8_lossy(&body), name)
    }

    /// Fetches the recipe a package is built from, as the site packs it.
    pub async fn recipe(&self, base: &str) -> Result<glib::Bytes, String> {
        let address = format!(
            "https://{SITE}/cgit/aur.git/snapshot/{}.tar.gz",
            coded(base)
        );
        let recipe = self.get(&address, RECIPE).await;
        recipe.ok_or_else(|| format!("The desktop could not fetch the recipe from {SITE}."))
    }
}

fn away() -> String {
    format!("The desktop could not reach {SITE}.")
}

/// Searches the community's packages. With several words it sends the
/// longest, and the next longest if that one is in too many packages.
pub async fn search(seeker: &Seeker, query: &str) -> Result<Value, String> {
    let asked = asked(query);
    if asked.is_empty() {
        return Err("Type at least two letters to search the community's packages.".to_owned());
    }
    let mut last = Trouble::TooMany;
    for word in asked.iter().take(2) {
        let read = match seeker.ask(word).await {
            Ok(body) => found(&body, query),
            Err(trouble) => Err(trouble),
        };
        match read {
            Err(Trouble::TooMany) => last = Trouble::TooMany,
            Err(other) => return Err(other.words()),
            Ok(mut rows) => {
                let have = gio::spawn_blocking(packages::foreign_names).await;
                let have = have.unwrap_or_default();
                // The site has no pictures, so the icon set on this computer says
                // which of these it can draw.
                for row in rows.as_array_mut().into_iter().flatten() {
                    let name = row["package"].as_str().unwrap_or("");
                    let (drawn, installed) = (packages::drawn(name), have.contains(name));
                    row["icon"] = json!(drawn.is_some());
                    row["installed"] = json!(installed);
                }
                return Ok(rows);
            }
        }
    }
    Err(last.words())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"resultcount":4,"type":"search","version":5,"results":[
        {"Name":"chromedriver","Description":"Standalone server (for google-chrome)","Version":"1-1","Maintainer":"a","NumVotes":52,"FirstSubmitted":1322505955,"LastModified":1797573611,"OutOfDate":null,"URL":"https://chromedriver.chromium.org/"},
        {"Name":"google-chrome-dev","Description":"The popular web browser by Google (Dev Channel)","Version":"160-1","Maintainer":"gromit","NumVotes":652,"FirstSubmitted":1244235731,"LastModified":1797686329,"OutOfDate":1797000000,"URL":"https://www.google.com/chrome"},
        {"Name":"google-chrome","Description":"The popular web browser by Google (Stable Channel)","Version":"159-1","Maintainer":"gromit","NumVotes":2377,"FirstSubmitted":1274819156,"LastModified":1797545739,"OutOfDate":null,"URL":"https://www.google.com/chrome"},
        {"Name":"google-earth","Description":"A 3D globe","Version":"7-1","Maintainer":null,"NumVotes":900,"FirstSubmitted":1,"LastModified":2,"OutOfDate":null,"URL":null},
        {"Name":"../etc","Description":"google chrome","Version":"1","Maintainer":"x","NumVotes":9999,"FirstSubmitted":1,"LastModified":2,"OutOfDate":null,"URL":null}]}"#;

    #[test]
    fn sends_one_word_and_codes_it() {
        assert_eq!(asked("Google  Chrome"), ["google", "chrome"]);
        assert_eq!(asked("a video editor"), ["editor", "video"]);
        assert!(asked("a").is_empty());
        assert!(asked("  ").is_empty());
        assert_eq!(
            address("google"),
            "https://aur.archlinux.org/rpc/v5/search/google?by=name-desc"
        );
        assert_eq!(
            address("c++/../x y"),
            "https://aur.archlinux.org/rpc/v5/search/c%2B%2B%2F..%2Fx%20y?by=name-desc"
        );
    }

    #[test]
    fn keeps_what_has_every_word_with_the_likeliest_first() {
        let rows = found(ANSWER, "Google Chrome").unwrap();
        let names: Vec<&str> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["package"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["google-chrome", "google-chrome-dev", "chromedriver"]
        );
        let first = &rows[0];
        assert_eq!(first["maintainer"], "gromit");
        assert_eq!(first["votes"], 2377);
        assert_eq!(first["added"], 1274819156u64);
        assert_eq!(first["flagged"], Value::Null);
        assert_eq!(first["community"], true);
        assert_eq!(
            first["page"],
            "https://aur.archlinux.org/packages/google-chrome"
        );
        assert_eq!(rows[1]["flagged"], 1797000000u64);
        // One nobody looks after says so with nothing where the name would be.
        let earth = found(ANSWER, "earth").unwrap();
        assert_eq!(earth[0]["maintainer"], Value::Null);
        assert_eq!(earth[0]["site"], "");
    }

    #[test]
    fn says_why_the_site_gave_nothing() {
        let many = r#"{"error":"Too many package results.","resultcount":0,"results":[],"type":"error","version":5}"#;
        assert_eq!(found(many, "a"), Err(Trouble::TooMany));
        let small = r#"{"error":"Query arg too small.","resultcount":0,"results":[],"type":"error","version":5}"#;
        let said =
            Trouble::Said("aur.archlinux.org would not search: Query arg too small.".to_owned());
        assert_eq!(found(small, "a"), Err(said));
        assert!(matches!(found("<html>", "a"), Err(Trouble::Said(_))));
        assert!(matches!(found("{}", "a"), Err(Trouble::Said(_))));
        let none = r#"{"resultcount":0,"results":[],"type":"search","version":5}"#;
        assert_eq!(found(none, "zzzz").unwrap(), json!([]));
    }

    #[test]
    fn reads_what_the_site_says_of_one_package() {
        let body = r#"{"resultcount":1,"results":[{"Description":"The popular web browser","FirstSubmitted":1274819156,"Maintainer":"gro<mit>\n","Name":"google-chrome","NumVotes":2377,"OutOfDate":null,"PackageBase":"google-chrome","URLPath":"/elsewhere"}],"type":"multiinfo","version":5}"#;
        let facts = facts(body, "google-chrome").unwrap();
        assert_eq!(facts.base, "google-chrome");
        assert_eq!(facts.maintainer.as_deref(), Some("gromit"));
        assert_eq!(
            (facts.votes, facts.added, facts.flagged),
            (2377, Some(1274819156), false)
        );
        let none = r#"{"resultcount":0,"results":[],"type":"multiinfo","version":5}"#;
        let why = super::facts(none, "nothing-here").unwrap_err();
        assert_eq!(why, "nothing-here is not among the community's packages.");
        let odd = body.replace(
            r#""PackageBase":"google-chrome""#,
            r#""PackageBase":"../x""#,
        );
        assert!(super::facts(&odd, "google-chrome").is_err());
    }
}
