//! Computers with real files, the real engine and a server in memory.

mod attacks;
mod crashes;
mod host;
mod kinds;
mod offers;
mod races;
mod used;

use super::*;
use crate::config::tests::TempDir;
use crate::correction_commands::{OutputSound, SoundStore};
use crate::eq_library_commands::{EqLibraryDraft, EqLibraryKind};
use crate::live_chain_tests::peak_eq;
use nf_sync::engine::{Choices, Engine, Outcome, Report, Server, ServerError, ThisComputer};
use nf_sync::keys::Seed;
use nf_sync::wire::DocumentEntry;
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The output that plays.
pub(crate) const SPEAKERS: &str = "speakers";
pub(crate) const CREDIT: &str = "Jane Doe · CC BY-SA 4.0";

/// The version and the envelope of each document.
type Stored = BTreeMap<String, (u64, Vec<u8>)>;

/// The account on the server.
#[derive(Clone, Default)]
struct Cloud(Rc<RefCell<Stored>>);

impl Server for Cloud {
    fn list(&mut self) -> Result<Vec<DocumentEntry>, ServerError> {
        let documents = self.0.borrow();
        let entry = |(id, (version, envelope)): (&String, &(u64, Vec<u8>))| DocumentEntry {
            id: id.clone(),
            version: *version,
            size: envelope.len() as u64,
            saved_at: 0,
        };
        Ok(documents.iter().map(entry).collect())
    }

    fn get(&mut self, id: &str) -> Result<(u64, Vec<u8>), ServerError> {
        let found = self.0.borrow().get(id).cloned();
        found.ok_or(ServerError::Changed)
    }

    fn put(&mut self, id: &str, version: u64, envelope: &[u8]) -> Result<(), ServerError> {
        let mut documents = self.0.borrow_mut();
        if version != documents.get(id).map_or(0, |(version, _)| *version) + 1 {
            return Err(ServerError::Changed);
        }
        documents.insert(id.to_owned(), (version, envelope.to_vec()));
        Ok(())
    }
}

/// What the app of a computer holds while it runs, for all of its threads.
#[derive(Clone)]
struct Running {
    app_data: PathBuf,
    profiles: ProfileStore,
    eqs: EqLibraryStore,
    mics: MicStore,
    config: ConfigManager,
    control: Arc<Mutex<CorrectionControl>>,
    busy: Arc<AtomicBool>,
    phones: Arc<Mutex<Vec<String>>>,
    told: Arc<Mutex<Vec<&'static str>>>,
}

impl Running {
    fn files(&self) -> Files {
        let here = self.clone();
        let (busy, phones, told) = (here.busy, here.phones, here.told);
        Files {
            app_data: here.app_data,
            profiles: here.profiles,
            eqs: here.eqs,
            mics: here.mics,
            config: here.config,
            control: here.control,
            system: std::env::consts::OS,
            tell: Box::new(move |what| {
                told.lock().expect("told").push(match what {
                    Told::Lists => "lists",
                    Told::Sound => "sound",
                    Told::Microphones => "microphones",
                    Told::Settings(..) => "settings",
                });
            }),
            is_busy: Box::new(move || busy.load(Ordering::Relaxed)),
            phones: Box::new(move || phones.lock().expect("phones").clone()),
        }
    }
}

/// A computer. Its app starts again for each sync, from what was saved.
pub(crate) struct Pc {
    pub(crate) store: FileStore,
    name: &'static str,
    seed: Rc<Seed>,
    cloud: Cloud,
    state: Arc<Mutex<Option<String>>>,
    running: Running,
    pub(crate) busy: Arc<AtomicBool>,
    phones: Arc<Mutex<Vec<String>>>,
    pub(crate) dir: TempDir,
}

/// Two computers of one account.
fn two() -> (Pc, Pc) {
    let seed = Rc::new(Seed::generate().expect("seed"));
    let cloud = Cloud::default();
    (
        Pc::of("Studio PC", &seed, &cloud),
        Pc::of("MacBook", &seed, &cloud),
    )
}

impl Pc {
    pub(crate) fn new(name: &'static str) -> Self {
        Self::of(
            name,
            &Rc::new(Seed::generate().expect("seed")),
            &Cloud::default(),
        )
    }

    fn of(name: &'static str, seed: &Rc<Seed>, cloud: &Cloud) -> Self {
        Self::on(TempDir::new(), name, seed, cloud)
    }

    /// Set up from a copy of everything that Neutrafi has on this computer.
    pub(crate) fn copy(&self, name: &'static str) -> Self {
        let dir = TempDir::new();
        copy_files(&self.dir.path, &dir.path);
        Self::on(dir, name, &self.seed, &self.cloud)
    }

    fn on(dir: TempDir, name: &'static str, seed: &Rc<Seed>, cloud: &Cloud) -> Self {
        let profiles = ProfileStore::new(dir.path.join("profiles"));
        profiles.ensure_seeded().expect("profiles");
        let mut control = CorrectionControl::default();
        control.restore(
            SoundStore::new(dir.path.join("sound.json")),
            profiles.clone(),
            Some(SPEAKERS),
        );
        let running = Running {
            app_data: dir.path.clone(),
            profiles,
            eqs: EqLibraryStore::new(dir.path.join("eq-library")),
            mics: MicStore::new(&dir.path),
            config: ConfigManager::open(dir.path.join("config.toml")),
            control: Arc::new(Mutex::new(control)),
            busy: Arc::default(),
            phones: Arc::default(),
            told: Arc::default(),
        };
        let state = Arc::<Mutex<Option<String>>>::default();
        let saved = state.clone();
        let remember: Remember = Box::new(move |state| {
            let text = serde_json::to_string(state).map_err(|error| error.to_string())?;
            *saved.lock().expect("state") = Some(text);
            Ok(())
        });
        Self {
            store: FileStore::on(running.files(), None, remember).expect("store"),
            name,
            seed: Rc::clone(seed),
            cloud: cloud.clone(),
            state,
            busy: running.busy.clone(),
            phones: running.phones.clone(),
            running,
            dir,
        }
    }

    fn this(&self) -> ThisComputer {
        ThisComputer {
            id: self.store.computer_id.clone(),
            name: self.name.to_owned(),
            system: self.files().system.to_owned(),
        }
    }

    fn engine(&self) -> Engine {
        let saved = self.state.lock().expect("state").clone();
        let saved = saved.map(|state| serde_json::from_str(&state).expect("state"));
        Engine::new(self.seed.keys().expect("keys"), self.this(), saved).expect("engine")
    }

    /// Sync, and let both sides come together at the first contact.
    fn sync(&mut self) -> Report {
        let choices = Choices {
            sound: true,
            settings: true,
        };
        for _ in 0..2 {
            let mut engine = self.engine();
            let mut cloud = self.cloud.clone();
            match engine.sync(&mut self.store, &mut cloud).expect("sync") {
                Outcome::Synced(report) => return report,
                Outcome::FirstContact(_) => {
                    engine.choose(&mut self.store, choices).expect("choose");
                }
            }
        }
        panic!("the account was met twice")
    }

    pub(crate) fn files(&self) -> &Files {
        &self.store.files
    }

    /// Without the description of the computer.
    pub(crate) fn documents(&mut self) -> BTreeMap<DocRef, Document> {
        let found = self.store.list().expect("list");
        assert_eq!(found.unreadable, [], "every file can be read");
        let synced = found.documents.into_iter();
        synced
            .filter(|document| document.doc.kind() != Kind::Computer)
            .map(|document| (document.doc.clone(), document))
            .collect()
    }

    pub(crate) fn document(&mut self, doc: &DocRef) -> Document {
        self.documents().remove(doc).expect("the document")
    }

    /// The person saves an EQ from the online search. Its id.
    pub(crate) fn save_eq(&self, id: Option<&str>, name: &str, gain_db: f32) -> DocRef {
        let draft = EqLibraryDraft {
            id: id.map(str::to_owned),
            name: name.to_owned(),
            kind: EqLibraryKind::My,
            source_format: None,
            file_name: None,
            sha256: None,
            credit: Some(CREDIT.to_owned()),
            eq: peak_eq(gain_db),
        };
        let entry = self.files().eqs.save(draft).expect("save");
        doc(Kind::Eq, &entry.id)
    }

    pub(crate) fn delete_eq(&self, eq: &DocRef) {
        self.files().eqs.delete(eq.id()).expect("delete");
    }

    /// The output plays an EQ of the library.
    pub(crate) fn load_eq(&self, output: &str, eq: &DocRef) {
        let entry = self.files().eqs.get(eq.id()).expect("entry");
        let mut control = self.files().control();
        control.set_eq_of(output, entry.eq);
        control.set_eq_entry_of(output, Some(entry.id));
    }

    pub(crate) fn sound_of(&self, output: &str) -> OutputSound {
        self.files().control().sound_of(output)
    }

    /// What the app does when it sees the connected outputs.
    pub(crate) fn name_outputs(&self, outputs: &[(&str, &str)]) {
        let mut control = self.files().control();
        control.name_outputs(outputs.iter().copied());
    }

    pub(crate) fn save_mic(&self, id: &str) -> DocRef {
        let file = crate::mic_library::tests::mic(id, "2026-01-01T00:00:00.000Z");
        self.files().mics.save(file).expect("save");
        doc(Kind::Microphone, id)
    }

    pub(crate) fn save_room(&self, name: &str) -> DocRef {
        let files = self.files();
        let saved = crate::room_commands::tests::save_room(&files.app_data, &files.profiles, name);
        doc(Kind::Profile, &saved.id)
    }

    /// The output is corrected by a profile.
    pub(crate) fn use_profile(&self, output: &str, profile: &DocRef) {
        let profile = self.files().profiles.get(profile.id()).expect("profile");
        let mut control = self.files().control();
        control
            .set_correction(output, &profile)
            .expect("correction");
    }

    /// The person turns the volume display on or off.
    pub(crate) fn change_osd(&self) {
        let config = &self.files().config;
        let section = serde_json::json!({ "osd": !config.config().hud.osd });
        config.set_section("hud", &section).expect("save");
    }

    /// What these outputs can take without an account.
    pub(crate) fn offers(&self, outputs: &[(String, String)]) -> String {
        let offers = super::offers::offers_for(self.files(), &[], outputs);
        serde_json::to_string(&offers).expect("json")
    }

    /// What was told since the last call.
    fn told(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.running.told.lock().expect("told"))
    }

    /// Every file under the app data folder that is no choice of this computer.
    pub(crate) fn all_files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut all = BTreeMap::new();
        for folder in ["profiles", "eq-library", "microphones", "room"] {
            add_files(&self.dir.path.join(folder), &mut all);
        }
        let config = self.dir.path.join("config.toml");
        all.insert(config.clone(), fs::read(config).expect("config"));
        all
    }
}

fn copy_files(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("dir");
    for item in fs::read_dir(from).expect("read") {
        let item = item.expect("item");
        let (path, to) = (item.path(), to.join(item.file_name()));
        if path.is_dir() {
            copy_files(&path, &to);
        } else {
            fs::copy(path, to).expect("copy");
        }
    }
}

fn add_files(folder: &Path, all: &mut BTreeMap<PathBuf, Vec<u8>>) {
    let Ok(items) = fs::read_dir(folder) else {
        return;
    };
    for item in items {
        let path = item.expect("item").path();
        if path.is_dir() {
            add_files(&path, all);
        } else {
            all.insert(path.clone(), fs::read(&path).expect("file"));
        }
    }
}

pub(crate) fn doc(kind: Kind, id: &str) -> DocRef {
    DocRef::new(kind, id).expect("id")
}

/// The document with one part changed.
fn with_part(document: &Document, name: &str, text: impl Into<String>) -> Document {
    let mut changed = document.clone();
    changed.parts.insert(name.to_owned(), text.into());
    changed
}
