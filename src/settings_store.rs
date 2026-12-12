use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const CHECKSUM: &str = "picture-browser-checksum";
const KEYS: [&str; 3] = [PREFERENCES, "window", "egui"];
pub const PREFERENCES: &str = "picture-browser-settings";

type State = BTreeMap<String, String>;

pub struct SettingsStore {
    directory: PathBuf,
    last_preferences: Option<String>,
}

impl SettingsStore {
    pub fn prepare(directory: PathBuf, scratch: &Path) -> io::Result<Self> {
        let store = Self {
            directory,
            last_preferences: None,
        };
        if let Some(state) = store.load() {
            fs::write(scratch, serialize(&state)?)?;
        }
        Ok(store)
    }

    pub fn remember_preferences(&mut self, settings: &crate::settings::Settings) {
        self.last_preferences = ron::to_string(settings).ok();
    }

    pub fn save(&mut self, storage: &dyn eframe::Storage) -> io::Result<()> {
        let mut state: State = KEYS
            .into_iter()
            .filter_map(|key| storage.get_string(key).map(|value| (key.to_owned(), value)))
            .collect();
        let preferences = state.get(PREFERENCES).cloned();

        fs::create_dir_all(&self.directory)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join("app.ron.lock"))?;
        lock.lock()?;

        let primary = self.directory.join("app.ron");
        let backup = self.directory.join("app.ron.bak");
        let previous = read_checked(&primary);
        let previous_good = previous.as_ref().cloned().or_else(|| read_checked(&backup));

        // An idle second window may have loaded preferences before another
        // window changed them. Keep the newer on-disk preferences in that case.
        if preferences == self.last_preferences {
            if let Some(latest) = previous_good
                .as_ref()
                .and_then(|state| state.get(PREFERENCES))
            {
                state.insert(PREFERENCES.into(), latest.clone());
            }
        }
        let already_saved = previous.as_ref().is_some_and(|previous| {
            previous.contains_key(CHECKSUM)
                && KEYS.iter().all(|&key| previous.get(key) == state.get(key))
        });
        if !already_saved {
            let next = encode(state)?;
            if let Some(previous) = previous {
                atomic_write(&backup, &encode(previous)?)?;
            } else if previous_good.is_none() {
                atomic_write(&backup, &next)?;
            }
            atomic_write(&primary, &next)?;
        }
        self.last_preferences = preferences;
        Ok(())
    }

    fn load(&self) -> Option<State> {
        read_checked(&self.directory.join("app.ron"))
            .or_else(|| read_checked(&self.directory.join("app.ron.bak")))
    }
}

fn serialize(state: &State) -> io::Result<String> {
    ron::to_string(state).map_err(io::Error::other)
}

fn encode(mut state: State) -> io::Result<String> {
    state.remove(CHECKSUM);
    let checksum = crc32fast::hash(serialize(&state)?.as_bytes());
    state.insert(CHECKSUM.into(), format!("{checksum:08x}"));
    serialize(&state)
}

fn read_checked(path: &Path) -> Option<State> {
    let raw = fs::read_to_string(path).ok()?;
    let mut state: State = ron::from_str(&raw).ok()?;
    if let Some(checksum) = state.remove(CHECKSUM) {
        let actual = crc32fast::hash(serialize(&state).ok()?.as_bytes());
        if checksum != format!("{actual:08x}") {
            return None;
        }
        state.insert(CHECKSUM.into(), checksum);
    }
    let preferences = state.get(PREFERENCES)?;
    ron::from_str::<crate::settings::Settings>(preferences).ok()?;
    Some(state)
}

fn atomic_write(path: &Path, state: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("No settings directory"))?;
    let mut pending = tempfile::NamedTempFile::new_in(directory)?;
    pending.write_all(state.as_bytes())?;
    pending.as_file().sync_all()?;
    pending.persist(path).map_err(|err| err.error)?;
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::SortBy;
    use crate::settings::Settings;

    #[derive(Default)]
    struct Memory(State);

    impl eframe::Storage for Memory {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn restores_previous_sort_if_primary_is_truncated_or_changed() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().to_owned();
        let scratch = directory.join("scratch.ron");
        let primary = directory.join("app.ron");
        let backup = directory.join("app.ron.bak");
        let mut store = SettingsStore::prepare(directory.clone(), &scratch).unwrap();
        let mut storage = Memory::default();
        let mut settings = Settings {
            sort_by: SortBy::Size,
            ..Settings::default()
        };
        eframe::set_value(&mut storage, PREFERENCES, &settings);
        store.save(&storage).unwrap();

        settings.sort_by = SortBy::Name;
        eframe::set_value(&mut storage, PREFERENCES, &settings);
        store.save(&storage).unwrap();
        let valid = fs::read_to_string(&primary).unwrap();
        assert!(valid.contains("sort_by:Name"));
        let tampered = valid.replace("sort_by:Name", "sort_by:Date");
        let backup_before = fs::read(&backup).unwrap();
        for corrupt in ["{", tampered.as_str()] {
            fs::write(&primary, corrupt).unwrap();
            assert!(read_checked(&primary).is_none());
            let mut recovered = SettingsStore::prepare(directory.clone(), &scratch).unwrap();
            let state = read_checked(&scratch).unwrap();
            let recovered_settings: Settings = ron::from_str(&state[PREFERENCES]).unwrap();
            assert_eq!(recovered_settings.sort_by, SortBy::Size);
            recovered.save(&Memory(state)).unwrap();
            assert!(read_checked(&primary).is_some());
            assert_eq!(fs::read(&backup).unwrap(), backup_before);
        }
    }

    #[test]
    fn migrates_legacy_settings_and_keeps_newer_preferences_from_another_window() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().to_owned();
        let primary = directory.join("app.ron");
        let legacy_settings = Settings {
            sort_by: SortBy::Size,
            ..Settings::default()
        };
        let mut legacy = Memory::default();
        eframe::set_value(&mut legacy, PREFERENCES, &legacy_settings);
        fs::write(&primary, serialize(&legacy.0).unwrap()).unwrap();
        let mut old_window =
            SettingsStore::prepare(directory.clone(), &directory.join("old.ron")).unwrap();
        old_window.remember_preferences(&legacy_settings);
        let mut new_window =
            SettingsStore::prepare(directory.clone(), &directory.join("new.ron")).unwrap();
        let new_settings = Settings {
            sort_by: SortBy::Name,
            ..legacy_settings.clone()
        };
        let mut new = Memory::default();
        eframe::set_value(&mut new, PREFERENCES, &new_settings);
        new_window.save(&new).unwrap();
        old_window.save(&legacy).unwrap();
        let state = read_checked(&primary).unwrap();
        assert!(state.contains_key(CHECKSUM));
        let saved: Settings = ron::from_str(&state[PREFERENCES]).unwrap();
        assert_eq!(saved.sort_by, SortBy::Name);
    }
}
