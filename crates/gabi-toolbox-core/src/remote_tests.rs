use super::*;
use crate::Installed;
use std::cell::RefCell;

/// A repository folder that records its downloads.
#[derive(Default)]
struct Repo {
    files: BTreeMap<String, Vec<u8>>,
    asked: RefCell<Vec<String>>,
    offline: bool,
}
impl Repo {
    fn put(&mut self, id: &str, folder: &str) {
        let sample = &bundled().unwrap()[0];
        let mut v: serde_json::Value = serde_json::from_slice(&sample.json).unwrap();
        v["id"] = id.into();
        v["folder"] = folder.into();
        let art = sample.app.artwork.clone();
        self.files
            .insert(format!("{id}.json"), v.to_string().into_bytes());
        self.files.insert(format!("{id}.png"), art);
    }
    fn remove(&mut self, id: &str) {
        self.files
            .retain(|name, _| name.split_once('.').unwrap().0 != id);
    }
    fn sync(&self, s: &Store) -> Result<Vec<String>> {
        let list = self.files.iter().map(|(name, data)| Listed {
            name: name.clone(),
            sha: blob(data),
            size: data.len() as u64,
        });
        self.asked.borrow_mut().clear();
        s.apply_catalog(list.collect(), |name| {
            if self.offline {
                return Err(ureq::Error::HostNotFound.into());
            }
            self.asked.borrow_mut().push(name.to_owned());
            Ok(self.files[name].clone())
        })
    }
}
fn ids(s: &Store) -> Vec<String> {
    s.catalog().unwrap().into_iter().map(|a| a.id).collect()
}
fn setup() -> Result<(tempfile::TempDir, Store, Repo)> {
    let home = tempfile::tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let mut repo = Repo::default();
    for Entry { app, json } in bundled()? {
        repo.files.insert(format!("{}.json", app.id), json);
        repo.files.insert(format!("{}.png", app.id), app.artwork);
    }
    Ok((home, s, repo))
}
#[test]
fn online_list_adds_apps_and_survives_mistakes() -> Result<()> {
    assert_eq!(blob(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    let (_home, s, mut repo) = setup()?;
    let built_in = ids(&s);
    repo.files.insert("README.md".into(), vec![]);
    // Files the launcher already has are not downloaded again.
    assert!(repo.sync(&s)?.is_empty());
    assert!(repo.asked.borrow().is_empty());
    assert_eq!(ids(&s), built_in);

    repo.put("newapp", "NewApp");
    assert!(repo.sync(&s)?.is_empty());
    assert_eq!(*repo.asked.borrow(), ["newapp.json", "newapp.png"]);
    assert!(ids(&s).contains(&"newapp".into()));
    let stamp = s.catalog_stamp();
    repo.sync(&s)?;
    assert_eq!(s.catalog_stamp(), stamp);

    // Broken entries are named. The last good version stays.
    let good = repo.files["newapp.json"].clone();
    repo.files.insert("newapp.json".into(), b"{".to_vec());
    repo.put("thief", "newAPP");
    repo.put("escape", "../outside");
    repo.files.insert("lonely.json".into(), good);
    let problems = repo.sync(&s)?;
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert_eq!(ids(&s).len(), built_in.len() + 1);
    for id in ["thief", "escape", "lonely"] {
        repo.remove(id);
    }

    // Without a connection everything stays as it was.
    repo.put("later", "Later");
    repo.offline = true;
    assert!(repo.sync(&s).is_err());
    assert_eq!(ids(&s).len(), built_in.len() + 1);
    Ok(())
}
#[test]
fn installed_apps_stay_manageable_when_their_entry_changes() -> Result<()> {
    let (_home, s, mut repo) = setup()?;
    repo.put("newapp", "NewApp");
    repo.sync(&s)?;
    let mut registry = s.registry()?;
    let receipt = Installed {
        version: "1.0.0".into(),
        files: BTreeMap::new(),
        extra: false,
    };
    registry.apps.insert("newapp".into(), receipt);
    s.write("installed.json", &registry)?;
    let find = || s.catalog().unwrap().into_iter().find(|a| a.id == "newapp");

    repo.put("newapp", "Elsewhere");
    assert_eq!(repo.sync(&s)?.len(), 1);
    assert_eq!(find().unwrap().folder, "NewApp");

    // Taken off the list: kept while installed, then gone.
    repo.remove("newapp");
    for _ in 0..2 {
        assert!(repo.sync(&s)?.is_empty());
        assert!(find().unwrap().retired);
    }
    registry.apps.clear();
    s.write("installed.json", &registry)?;
    assert!(find().is_none());
    Ok(())
}
