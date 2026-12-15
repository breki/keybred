//! Saved project roots for the new-tab picker.

mod worktrees;

use std::borrow::Cow;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::preferences::write_config;

pub(crate) use worktrees::{Worktree, project_worktrees};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectColor {
    #[default]
    Blue,
    Green,
    Peach,
    Lavender,
    Teal,
    Rose,
    Gold,
    Sky,
    Coral,
    Lime,
    Orchid,
    Copper,
    Indigo,
    Mint,
    Amber,
    Magenta,
    Aqua,
    Olive,
    Plum,
    Sand,
    Steel,
    Emerald,
    Red,
    Lilac,
}

impl ProjectColor {
    pub(crate) const ALL: [Self; 24] = [
        Self::Blue,
        Self::Green,
        Self::Peach,
        Self::Lavender,
        Self::Teal,
        Self::Rose,
        Self::Gold,
        Self::Sky,
        Self::Coral,
        Self::Lime,
        Self::Orchid,
        Self::Copper,
        Self::Indigo,
        Self::Mint,
        Self::Amber,
        Self::Magenta,
        Self::Aqua,
        Self::Olive,
        Self::Plum,
        Self::Sand,
        Self::Steel,
        Self::Emerald,
        Self::Red,
        Self::Lilac,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Green => "Green",
            Self::Peach => "Peach",
            Self::Lavender => "Lavender",
            Self::Teal => "Teal",
            Self::Rose => "Rose",
            Self::Gold => "Gold",
            Self::Sky => "Sky",
            Self::Coral => "Coral",
            Self::Lime => "Lime",
            Self::Orchid => "Orchid",
            Self::Copper => "Copper",
            Self::Indigo => "Indigo",
            Self::Mint => "Mint",
            Self::Amber => "Amber",
            Self::Magenta => "Magenta",
            Self::Aqua => "Aqua",
            Self::Olive => "Olive",
            Self::Plum => "Plum",
            Self::Sand => "Sand",
            Self::Steel => "Steel",
            Self::Emerald => "Emerald",
            Self::Red => "Red",
            Self::Lilac => "Lilac",
        }
    }

    pub(crate) fn rgb(self) -> u32 {
        match self {
            Self::Blue => 0x89_b4_fa,
            Self::Green => 0xa6_e3_a1,
            Self::Peach => 0xfa_b3_87,
            Self::Lavender => 0xcb_a6_f7,
            Self::Teal => 0x94_e2_d5,
            Self::Rose => 0xf3_8b_a8,
            Self::Gold => 0xf9_e2_af,
            Self::Sky => 0x74_c7_ec,
            Self::Coral => 0xff_85_76,
            Self::Lime => 0xc3_db_68,
            Self::Orchid => 0xe9_98_e6,
            Self::Copper => 0xd5_97_70,
            Self::Indigo => 0x8c_92_f5,
            Self::Mint => 0xc1_ef_d4,
            Self::Amber => 0xff_c0_54,
            Self::Magenta => 0xf3_73_b7,
            Self::Aqua => 0x61_de_e1,
            Self::Olive => 0xad_b4_77,
            Self::Plum => 0xbb_88_bb,
            Self::Sand => 0xdf_be_a2,
            Self::Steel => 0xa2_b3_d0,
            Self::Emerald => 0x59_ce_a0,
            Self::Red => 0xec_6d_80,
            Self::Lilac => 0xdd_cf_ff,
        }
    }

    pub(crate) fn step(self, forwards: bool) -> Self {
        let index = Self::ALL
            .iter()
            .position(|color| *color == self)
            .unwrap_or_default();
        let len = Self::ALL.len();
        Self::ALL[(index + if forwards { 1 } else { len - 1 }) % len]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ProjectAppearance {
    pub(crate) color: ProjectColor,
    pub(crate) font: Option<ProjectFont>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ProjectFont {
    pub(crate) family: String,
    pub(crate) size: u16,
    pub(crate) line_height: u16,
}

#[derive(Deserialize, Serialize)]
struct Project {
    root: PathBuf,
    appearance: ProjectAppearance,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedProject {
    Project(Project),
    Root(PathBuf),
}

#[derive(Default)]
pub(crate) struct Projects {
    entries: Vec<Project>,
}

impl Projects {
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        let contents = match fs::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error),
        };
        let records: Vec<SavedProject> = serde_json::from_slice(&contents)?;
        let mut entries = Vec::new();
        let mut legacy = Vec::new();
        for record in records {
            match record {
                SavedProject::Project(project)
                    if project.root.is_absolute() =>
                {
                    entries.push(project);
                }
                SavedProject::Root(root) if root.is_absolute() => {
                    legacy.push(root);
                }
                _ => {}
            }
        }
        entries.sort_by(|first, second| first.root.cmp(&second.root));
        entries.dedup_by(|first, second| first.root == second.root);
        let mut projects = Self { entries };
        for root in legacy {
            projects.insert(root);
        }
        Ok(projects)
    }

    pub(crate) fn matching(&self, query: &str) -> impl Iterator<Item = &Path> {
        let query = query.trim().to_lowercase();
        self.entries
            .iter()
            .map(|project| project.root.as_path())
            .filter(move |root| {
                query.is_empty()
                    || root.to_string_lossy().to_lowercase().contains(&query)
            })
    }

    pub(crate) fn add(
        &mut self,
        root: PathBuf,
        path: Option<&Path>,
    ) -> io::Result<()> {
        self.update(path, |projects| projects.insert(root))
    }

    pub(crate) fn remove(
        &mut self,
        root: &Path,
        path: Option<&Path>,
    ) -> io::Result<()> {
        self.update(path, |projects| {
            if let Ok(index) = projects.index(root) {
                projects.entries.remove(index);
                true
            } else {
                false
            }
        })
    }

    pub(crate) fn for_directory(
        &mut self,
        directory: &Path,
        store: Option<&Path>,
    ) -> io::Result<PathBuf> {
        let directory = project_root(directory)?;
        let inferred =
            if directory.ancestors().any(|path| self.index(path).is_ok()) {
                None
            } else {
                worktrees::infer_root(&directory)
            };
        let mut root = directory.clone();
        self.update(store, |projects| {
            if let Some(ancestor) = directory
                .ancestors()
                .find(|path| projects.index(path).is_ok())
            {
                ancestor.clone_into(&mut root);
                false
            } else {
                root = inferred.unwrap_or(directory);
                projects.insert(root.clone())
            }
        })?;
        Ok(root)
    }

    pub(crate) fn appearance(&self, root: &Path) -> ProjectAppearance {
        self.index(root).ok().map_or_else(
            || ProjectAppearance {
                color: self.next_color(),
                font: None,
            },
            |index| self.entries[index].appearance.clone(),
        )
    }

    pub(crate) fn color(&self, root: &Path) -> ProjectColor {
        self.index(root).ok().map_or_else(
            || self.next_color(),
            |index| self.entries[index].appearance.color,
        )
    }

    pub(crate) fn save_appearance(
        &mut self,
        root: PathBuf,
        appearance: ProjectAppearance,
        path: Option<&Path>,
    ) -> io::Result<()> {
        self.update(path, |projects| projects.set_appearance(root, appearance))
    }

    pub(crate) fn set_appearance(
        &mut self,
        root: PathBuf,
        appearance: ProjectAppearance,
    ) -> bool {
        match self.index(&root) {
            Ok(index) => {
                let saved = &mut self.entries[index].appearance;
                let changed = *saved != appearance;
                *saved = appearance;
                changed
            }
            Err(index) => {
                self.entries.insert(index, Project { root, appearance });
                true
            }
        }
    }

    fn update(
        &mut self,
        path: Option<&Path>,
        update: impl FnOnce(&mut Self) -> bool,
    ) -> io::Result<()> {
        let Some(path) = path else {
            update(self);
            return Ok(());
        };
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut latest = Self::load(path)?;
        if update(&mut latest) {
            let contents = serde_json::to_string_pretty(&latest.entries)?;
            write_config(path, &contents)?;
        }
        *self = latest;
        Ok(())
    }

    fn insert(&mut self, root: PathBuf) -> bool {
        let Err(index) = self.index(&root) else {
            return false;
        };
        let appearance = ProjectAppearance {
            color: self.next_color(),
            font: None,
        };
        self.entries.insert(index, Project { root, appearance });
        true
    }

    fn index(&self, root: &Path) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|project| project.root.as_path().cmp(root))
    }

    fn next_color(&self) -> ProjectColor {
        ProjectColor::ALL
            .into_iter()
            .find(|color| {
                !self
                    .entries
                    .iter()
                    .any(|entry| entry.appearance.color == *color)
            })
            .unwrap_or(
                ProjectColor::ALL[self.entries.len() % ProjectColor::ALL.len()],
            )
    }
}

pub(crate) fn project_root(path: &Path) -> io::Result<PathBuf> {
    let root = path.canonicalize()?;
    if !root.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "choose a folder",
        ));
    }
    Ok(root)
}

pub(crate) fn launch_directory(
    root: &Path,
    folder: &Path,
) -> io::Result<PathBuf> {
    let root = project_root(root)?;
    let directory = project_root(&root.join(folder))?;
    if directory.starts_with(&root) {
        Ok(directory)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "choose a folder inside this project",
        ))
    }
}

pub(crate) fn project_name(root: &Path) -> Cow<'_, str> {
    root.file_name()
        .map_or_else(|| root.to_string_lossy(), |name| name.to_string_lossy())
}

pub(crate) fn project_store(terminal_config: &Path) -> PathBuf {
    terminal_config.with_file_name("projects.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_a_saved_project_leaves_its_folder_and_other_projects() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let keep = temp.path().join("keep");
        let worktree = first.join("worktree");
        fs::create_dir_all(&worktree).unwrap();
        fs::write(worktree.join("tracked.txt"), "keep this").unwrap();
        let store = temp.path().join("projects.json");
        let mut projects = Projects::default();
        projects.add(first.clone(), Some(&store)).unwrap();
        Projects::load(&store)
            .unwrap()
            .add(keep.clone(), Some(&store))
            .unwrap();
        projects.remove(&first, Some(&store)).unwrap();
        projects.remove(&first, Some(&store)).unwrap();
        assert_eq!(
            Projects::load(&store)
                .unwrap()
                .matching("")
                .collect::<Vec<_>>(),
            [keep.as_path()]
        );
        assert_eq!(
            fs::read_to_string(worktree.join("tracked.txt")).unwrap(),
            "keep this"
        );
    }

    #[test]
    fn finds_closest_project_ancestor_or_creates_the_working_directory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let broad = root.join("source");
        let nested = broad.join("app");
        let directory = nested.join("crates");
        let other = root.join("other");
        for folder in [&directory, &other] {
            fs::create_dir_all(folder).unwrap();
        }
        let store = root.join("projects.json");
        let mut projects = Projects::default();
        projects.add(broad, Some(&store)).unwrap();
        let mut second_instance = Projects::load(&store).unwrap();
        second_instance.add(nested.clone(), Some(&store)).unwrap();
        assert_eq!(
            projects.for_directory(&directory, Some(&store)).unwrap(),
            nested
        );
        assert_eq!(
            projects.for_directory(&other, Some(&store)).unwrap(),
            other
        );
        assert_eq!(Projects::load(&store).unwrap().matching("").count(), 3);
    }

    #[test]
    fn launch_directory_must_be_a_folder_inside_the_project() {
        let project = std::env::current_dir().unwrap();
        let subfolder = project.join("src");
        assert_eq!(
            launch_directory(&project, Path::new("")).unwrap(),
            project_root(&project).unwrap()
        );
        assert_eq!(
            launch_directory(&project, Path::new("src")).unwrap(),
            project_root(&subfolder).unwrap()
        );
        assert_eq!(
            launch_directory(&project, &subfolder).unwrap(),
            project_root(&subfolder).unwrap()
        );
        assert!(launch_directory(&project, Path::new("..")).is_err());
        assert!(launch_directory(&project, Path::new("Cargo.toml")).is_err());
    }

    #[test]
    fn assigns_24_unique_colors_without_recoloring_existing_projects() {
        let mut projects = Projects::default();
        let roots: Vec<_> = (0..24)
            .rev()
            .map(|index| PathBuf::from(format!("project-{index}")))
            .collect();
        for root in &roots {
            projects.add(root.clone(), None).unwrap();
        }
        let colors = roots
            .iter()
            .map(|root| projects.color(root).rgb())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(colors.len(), 24);
        let first = &roots[0];
        let color = projects.color(first);
        projects
            .add(PathBuf::from("additional-project"), None)
            .unwrap();
        assert_eq!(projects.color(first), color);
        assert_eq!(color.step(true).step(false), color);
    }

    #[test]
    fn legacy_roots_get_distinct_colors_and_appearance_survives_reload() {
        let directory = std::env::temp_dir()
            .join(format!("keybred-project-appearance-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let store = directory.join("projects.json");
        let first = directory.join("first");
        let second = directory.join("second");
        fs::write(&store, serde_json::to_string(&[&first, &second]).unwrap())
            .unwrap();
        let mut projects = Projects::load(&store).unwrap();
        assert_ne!(
            projects.appearance(&first).color,
            projects.appearance(&second).color,
        );
        let expected = ProjectAppearance {
            color: ProjectColor::Peach,
            font: Some(ProjectFont {
                family: "Fira Code".into(),
                size: 23,
                line_height: 110,
            }),
        };
        projects
            .save_appearance(first.clone(), expected.clone(), Some(&store))
            .unwrap();
        assert_eq!(
            Projects::load(&store).unwrap().appearance(&first),
            expected
        );
        assert!(
            Projects::load(&store)
                .unwrap()
                .appearance(&second)
                .font
                .is_none()
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn project_roots_reload_and_match_by_name_or_path() {
        let directory = std::env::temp_dir()
            .join(format!("keybred-projects-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let project = directory.join("Rust Tools");
        fs::create_dir(&project).unwrap();
        let store = directory.join("projects.json");

        assert!(
            Projects::load(&store)
                .unwrap()
                .matching("")
                .next()
                .is_none()
        );
        let root = project_root(&project).unwrap();
        let mut projects = Projects::default();
        projects.add(root.clone(), Some(&store)).unwrap();
        projects.add(root.clone(), Some(&store)).unwrap();
        let loaded = Projects::load(&store).unwrap();
        assert_eq!(
            loaded.matching("rust").collect::<Vec<_>>(),
            vec![root.as_path()]
        );
        assert_eq!(loaded.matching("keybred-projects").count(), 1);
        assert_eq!(loaded.matching("unrelated").count(), 0);
        assert!(project_root(&store).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn adding_keeps_entries_saved_by_another_window() {
        let directory = std::env::temp_dir()
            .join(format!("keybred-projects-merge-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let store = directory.join("projects.json");
        let mut first = Projects::default();
        let mut second = Projects::default();
        first.add(directory.join("first"), Some(&store)).unwrap();
        second.add(directory.join("second"), Some(&store)).unwrap();
        assert_eq!(second.matching("").count(), 2);
        fs::write(&store, "broken").unwrap();
        assert!(second.add(directory.join("third"), Some(&store)).is_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "broken");
        fs::remove_dir_all(directory).unwrap();
    }
}
