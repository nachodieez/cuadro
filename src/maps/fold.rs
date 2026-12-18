//! A map as a folder of columns: `(` shows its keys as columns in its place, `)` puts
//! the map back.
//!
//! Every key of a map is a column that the reader ([`super::read`]) has already made,
//! named by its path (`details.channel`, `details.shipping.method`). Opening a map adds
//! the columns it needs to the table (as the last ones, so no index moves), draws them
//! where the map was and folds the map away; closing folds the key columns away and
//! draws the map again. A folded column is neither drawn nor counted as hidden, and it
//! keeps its filters and sorts, which the status line still names. Opening and closing
//! change the layout and [`super::MapsState::folders`], both part of [`crate::app::Shape`],
//! so each is one step for `U`.
//!
//! `(` opens the keys found in at least [`config::MAP_OPEN_SHARE`]% of the rows, at most
//! [`config::MAP_OPEN_MAX`] of them, the most common first. The other keys stay together
//! in one `map.…` column, a smaller map of only those keys, which `(` opens whole.

use super::read::{self, MapRead};
use super::{Folder, Job, Then};
use crate::app::{App, Mode};
use crate::config;
use polars::prelude::*;
use rayon::prelude::*;
use std::sync::Arc;

impl App {
    /// The text of a column of the loaded table.
    fn map_text(&self, name: &str) -> Option<StringChunked> {
        self.df
            .column(name)
            .ok()?
            .as_materialized_series()
            .str()
            .ok()
            .cloned()
    }

    /// What the reader made of the map column `col`, read now when it is small, or
    /// started off the screen's thread when it is large: then `None`, the status line
    /// says `reading …`, and [`App::maps_tick`] does `then` once the read is in. While
    /// another map is being read, `then` waits for its turn. The column list (`Then::List`)
    /// does not wait: it asks again.
    pub fn map_read(&mut self, col: usize, then: Then) -> Option<Arc<MapRead>> {
        let name = self.headers.get(col)?.clone();
        if let Some(read) = self.maps.reads.get(&name) {
            return Some(read.clone());
        }
        if self.maps.job.is_none() {
            if let Some(read) = self.start_read(&name) {
                return Some(read);
            }
        }
        if then != Then::List && self.maps.job.is_some() {
            let asked = (name.clone(), then);
            if !self.maps.waiting.contains(&asked) {
                self.maps.waiting.push(asked);
            }
            self.status = Some(format!(" reading {name}… "));
        }
        None
    }

    /// Reads the map `name`: now when it is small, and then returns it, or off the
    /// screen's thread when it is large, as [`super::MapsState::job`].
    fn start_read(&mut self, name: &str) -> Option<Arc<MapRead>> {
        let text = self.map_text(name)?;
        if text.clone().into_series().estimated_size() <= self.maps.background_from {
            let read = Arc::new(read::read(&text));
            self.maps.reads.insert(name.to_string(), read.clone());
            return Some(read);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // The tab may be gone by the time the read is in: nobody to tell then.
            let _ = tx.send(read::read(&text));
        });
        self.maps.job = Some(Job {
            name: name.to_string(),
            rx,
        });
        None
    }

    /// What the reader made of the map named `name`: a column of the table, or a key
    /// column met on the way to a nested key. Read now, on the screen's thread.
    fn read_named(&mut self, name: &str) -> Option<Arc<MapRead>> {
        if let Some(read) = self.maps.reads.get(name) {
            return Some(read.clone());
        }
        let text = self.map_text(name)?;
        let read = Arc::new(read::read(&text));
        self.maps.reads.insert(name.to_string(), read.clone());
        Some(read)
    }

    /// While the event loop waits for a key: takes in a read that was running off the
    /// screen's thread, does what was asked of that map, and starts the read the next
    /// request waits for. Returns whether there is something new to draw.
    pub fn maps_tick(&mut self) -> bool {
        let Some(job) = self.maps.job.as_ref() else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(read) => {
                let name = job.name.clone();
                self.maps.job = None;
                self.maps.reads.insert(name, Arc::new(read));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                // A key took the line away: say again what is being waited for.
                let waited = self.maps.waiting.iter().find(|(name, _)| self.drawn(name));
                if let (None, Some((name, _))) = (&self.status, waited) {
                    self.status = Some(format!(" reading {name}… "));
                    return true;
                }
                return false;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let name = job.name.clone();
                self.maps.job = None;
                self.maps.waiting.retain(|(n, _)| *n != name);
                self.status = Some(format!(" ✗ Could not read {name} "));
            }
        }
        self.run_waiting();
        true
    }

    /// Whether the column `name` is drawn: neither folded away by a map nor hidden.
    fn drawn(&self, name: &str) -> bool {
        self.headers
            .iter()
            .position(|h| h == name)
            .is_some_and(|col| self.layout.position(col).is_some())
    }

    /// Does what was asked of maps whose reads are in, in the order it was asked, until
    /// a map must first be read off the screen's thread: that read starts. What was
    /// asked of a column no longer drawn (its map was closed, or it was hidden) is
    /// dropped.
    fn run_waiting(&mut self) {
        while self.maps.job.is_none() {
            let Some((name, _)) = self.maps.waiting.first().cloned() else {
                return;
            };
            let asked: Vec<Then> = self
                .maps
                .waiting
                .iter()
                .filter(|(n, _)| *n == name)
                .map(|(_, then)| then.clone())
                .collect();
            self.maps.waiting.retain(|(n, _)| *n != name);
            let reading = format!(" reading {name}… ");
            let col = self.headers.iter().position(|h| *h == name);
            let Some(col) = col.filter(|&c| self.layout.position(c).is_some()) else {
                if self.status.as_deref() == Some(reading.as_str()) {
                    self.status = None;
                }
                continue;
            };
            let read = match self.maps.reads.get(&name).cloned() {
                Some(read) => read,
                None => match self.start_read(&name) {
                    Some(read) => read,
                    None => {
                        if self.maps.job.is_some() {
                            // Its turn: the requests wait for this read now.
                            let back = asked.into_iter().map(|then| (name.clone(), then));
                            self.maps.waiting.splice(0..0, back);
                            self.status = Some(reading);
                        }
                        continue;
                    }
                },
            };
            self.status = None;
            for then in asked {
                let free = self.mode == Mode::Normal && !self.groupby.active && !self.show_help;
                if !free {
                    self.status = Some(format!(" ✓ {name} is read: press the key again "));
                    continue;
                }
                match then {
                    Then::Open => self.open_with(col, &read),
                    Then::Keys => self.open_map_keys(col),
                    Then::Path(path) => {
                        self.add_path_column(col, &path);
                    }
                    Then::Pick(pick) => self.open_key_picker(col, pick),
                    Then::Chart => self.chart_map(col),
                    Then::List => {}
                }
                self.checkpoint();
            }
        }
    }

    /// `(`: opens the map under the cursor as columns.
    pub fn open_map(&mut self, col: usize) {
        let Some(name) = self.headers.get(col).cloned() else {
            return;
        };
        if self.groupby.active {
            self.status = Some(" ✗ Ungroup first (B): a map opens on the rows ".into());
            return;
        }
        if !self.is_map_column(col) {
            self.status = Some(format!(
                " ✗ {name} holds no maps: ( opens a column of maps "
            ));
            return;
        }
        if let Some(read) = self.map_read(col, Then::Open) {
            self.open_with(col, &read);
        }
    }

    /// The map a column's keys belong to: the map itself, or for a `map.…` column the
    /// map whose keys it holds.
    pub(crate) fn parent_of(&self, name: &str) -> String {
        self.maps
            .rest
            .get(name)
            .map_or_else(|| name.to_string(), |(map, _)| map.clone())
    }

    /// The name of the column of `key` in `parent`: `parent.key` (or `parent["key"]`),
    /// unless a column of the table that is not this key already has that name: a real
    /// column is never taken for a key column.
    pub(crate) fn key_column_name(&self, parent: &str, key: &str) -> String {
        let same = |name: &String| {
            self.key_columns
                .get(name)
                .is_some_and(|(p, k)| p == parent && k == key)
        };
        let free = |name: &String| !self.headers.contains(name) || same(name);
        let plain = super::key_name(parent, key);
        if free(&plain) {
            return plain;
        }
        let quoted = super::quoted_key_name(parent, key);
        if free(&quoted) {
            return quoted;
        }
        (2..)
            .map(|n| format!("{quoted} {n}"))
            .find(|name| free(name))
            .unwrap_or(quoted)
    }

    /// The name of the `map.…` column of `parent` holding `keys`.
    fn rest_column_name(&self, parent: &str, keys: &[String]) -> String {
        let free = |name: &String| {
            !self.headers.contains(name)
                || self
                    .maps
                    .rest
                    .get(name)
                    .is_some_and(|(p, k)| p == parent && k == keys)
        };
        let plain = super::rest_name(parent);
        if free(&plain) {
            return plain;
        }
        (2..)
            .map(|n| format!("{plain} {n}"))
            .find(|name| free(name))
            .unwrap_or(plain)
    }

    /// Opens the map column `col` with what the reader made of it.
    fn open_with(&mut self, col: usize, read: &MapRead) {
        let name = self.headers[col].clone();
        if self.maps.folders.iter().any(|f| f.map == name) {
            self.status = Some(format!(
                " ✗ {name} is open already: ) on one of its keys closes it "
            ));
            return;
        }
        if self.layout.folded.contains(&col) {
            self.status = Some(format!(" ✗ {name} is not on screen: its map is closed "));
            return;
        }
        if read.by_data {
            self.status = Some(format!(
                " ✗ {name} has {} keys, keyed by data: L opens it as rows ",
                crate::app::group_digits(&read.keys.len().to_string())
            ));
            return;
        }
        if read.keys.is_empty() {
            self.status = Some(format!(" ✗ {name} has no keys: every map in it is empty "));
            return;
        }
        // A key that is always `null` or empty has nothing to show: it is not opened,
        // and not put in the `map.…` column either.
        let valued: Vec<usize> = (0..read.keys.len())
            .filter(|&i| read.keys[i].1 > 0)
            .collect();
        if valued.is_empty() {
            self.status = Some(format!(
                " ✗ {name} has no values: every key in it is null or empty "
            ));
            return;
        }
        let rest_of = self.maps.rest.contains_key(&name);
        let parent = self.parent_of(&name);
        // A `map.…` column opens whole: its keys are the rare ones.
        let total = self.df.height().max(1);
        let chosen: Vec<usize> = if rest_of {
            valued.clone()
        } else {
            let common: Vec<usize> = valued
                .iter()
                .copied()
                .filter(|&i| read.keys[i].1 * 100 >= config::MAP_OPEN_SHARE * total)
                .take(config::MAP_OPEN_MAX)
                .collect();
            if common.is_empty() {
                // No key is common: the most common ones open all the same.
                valued.iter().copied().take(config::MAP_OPEN_MAX).collect()
            } else {
                common
            }
        };
        let others: Vec<usize> = valued.into_iter().filter(|i| !chosen.contains(i)).collect();

        let mut names = Vec::new();
        let mut new = Vec::new();
        for &i in &chosen {
            let key = &read.keys[i].0;
            let column_name = self.key_column_name(&parent, key);
            if !self.headers.contains(&column_name) {
                new.push(
                    read.columns[i]
                        .clone()
                        .with_name(column_name.as_str().into()),
                );
            }
            self.key_columns
                .insert(column_name.clone(), (parent.clone(), key.clone()));
            names.push(column_name);
        }
        let rest_keys: Vec<String> = others.iter().map(|&i| read.keys[i].0.clone()).collect();
        if !rest_keys.is_empty() {
            let rest = self.rest_column_name(&parent, &rest_keys);
            if !self.headers.contains(&rest) {
                new.push(rest_column(&rest, read, &others));
            }
            self.maps
                .rest
                .insert(rest.clone(), (parent.clone(), rest_keys.clone()));
            names.push(rest.clone());
        }
        self.add_columns(new, col);

        // The key columns where the map was, in order; the map folded away.
        self.fold_into(col, names);
        let keys = if chosen.len() == 1 { "key" } else { "keys" };
        self.status = Some(if rest_keys.is_empty() {
            format!(" ✓ {name}: {} {keys} opened ", chosen.len())
        } else {
            format!(
                " ✓ {name}: {} {keys} opened, {} more in {} ",
                chosen.len(),
                rest_keys.len(),
                super::rest_name(&parent)
            )
        });
    }

    /// `)`: closes the open map that the column under the cursor is a key of, and every
    /// map opened inside it. The map is drawn again where its keys were.
    pub fn close_map(&mut self, col: usize) {
        let Some(name) = self.headers.get(col).cloned() else {
            return;
        };
        if self.groupby.active {
            self.status = Some(" ✗ Ungroup first (B): a map closes on the rows ".into());
            return;
        }
        let folders = &self.maps.folders;
        let Some(at) = folders.iter().rposition(|f| f.columns.contains(&name)) else {
            self.status = Some(format!(
                " ✗ {name} is not a key of an open map: ( opens a map "
            ));
            return;
        };
        // The folder, and every folder opened inside it.
        let mut closing = vec![at];
        let mut i = 0;
        while i < closing.len() {
            let inside: Vec<usize> = (0..folders.len())
                .filter(|j| {
                    !closing.contains(j) && folders[closing[i]].columns.contains(&folders[*j].map)
                })
                .collect();
            closing.extend(inside);
            i += 1;
        }
        let map = folders[at].map.clone();
        let fold: Vec<String> = closing
            .iter()
            .flat_map(|&j| folders[j].columns.iter().cloned())
            .collect();
        for column in fold {
            if let Some(index) = self.headers.iter().position(|h| *h == column) {
                self.layout.folded.insert(index);
                self.layout.pinned.retain(|c| *c != index);
            }
        }
        closing.sort_unstable_by(|a, b| b.cmp(a));
        for j in closing {
            self.maps.folders.remove(j);
        }
        let map_col = self.headers.iter().position(|h| *h == map);
        if let Some(map_col) = map_col {
            self.layout.folded.remove(&map_col);
        }
        self.layout.rebuild(self.headers.len());
        if let Some(map_col) = map_col {
            self.state.select_column(Some(map_col));
        }
        self.clear_selection();
        self.status = Some(format!(" ✓ {map} closed "));
    }

    /// Makes columns of the keys `keys` of the map column `map_col`, in that order, drawn
    /// right after the map, and returns them. A key that already has its column is not
    /// added twice: that column is shown. Nothing while the table is grouped: the maps
    /// are not in that table.
    pub fn add_key_columns(&mut self, map_col: usize, keys: &[String]) -> Vec<usize> {
        if self.groupby.active {
            self.status = Some(" ✗ Ungroup first (B): a key becomes a column of the rows ".into());
            return Vec::new();
        }
        let Some(map) = self.headers.get(map_col).cloned() else {
            return Vec::new();
        };
        let Some(read) = self.map_read(map_col, Then::List) else {
            return Vec::new();
        };
        let parent = self.parent_of(&map);
        let mut names = Vec::new();
        let mut new = Vec::new();
        for key in keys {
            let name = self.key_column_name(&parent, key);
            if !self.headers.contains(&name) {
                // From the table as it was loaded, so the column has a value for every
                // row, filtered out or not.
                let column = match read.column(key) {
                    Some(column) => column.clone(),
                    None if read.by_data => match self.map_text(&map) {
                        Some(text) => read::read_one(&text, key),
                        None => continue,
                    },
                    None => continue,
                };
                new.push(column.with_name(name.as_str().into()));
            }
            self.key_columns
                .insert(name.clone(), (parent.clone(), key.clone()));
            names.push(name);
        }
        self.add_columns(new, map_col);
        let indexes: Vec<usize> = names
            .iter()
            .filter_map(|n| self.headers.iter().position(|h| h == n))
            .collect();
        for &index in &indexes {
            if self.layout.folded.remove(&index) {
                self.layout.rebuild(self.headers.len());
            }
            self.show_column(index);
        }
        indexes
    }

    /// `c` on a line of the value viewer: makes the key at `path` in the map column
    /// `map_col` a column (`details.shipping.method`), drawn right after the map. The
    /// maps on the way are read as they come, and are not added.
    pub fn add_path_column(&mut self, map_col: usize, path: &[String]) -> Option<usize> {
        let (first, deeper) = path.split_first()?;
        if self.groupby.active {
            self.status = Some(" ✗ Ungroup first (B): a key becomes a column of the rows ".into());
            return None;
        }
        let map = self.headers.get(map_col).cloned()?;
        self.map_read(map_col, Then::Path(path.to_vec()))?;
        let made = if deeper.is_empty() {
            self.add_key_column(map_col, first)
        } else {
            let mut parent = self.parent_of(&map);
            let mut name = String::new();
            let mut column = None;
            for key in path {
                name = self.key_column_name(&parent, key);
                self.key_columns
                    .insert(name.clone(), (parent.clone(), key.clone()));
                column = self.made_column(&name);
                if column.is_none() {
                    break;
                }
                parent = name.clone();
            }
            match column {
                Some(_) if self.headers.contains(&name) => {
                    let index = self.headers.iter().position(|h| *h == name);
                    if let Some(index) = index {
                        self.layout.folded.remove(&index);
                        self.show_column(index);
                    }
                    index
                }
                Some(column) => self.add_columns(vec![column], map_col).first().copied(),
                None => None,
            }
        };
        match made {
            Some(col) => {
                let name = self.headers[col].clone();
                self.state.select_column(Some(col));
                self.status = Some(format!(" ✓ {name} is now a column "));
            }
            None => {
                if self.status.is_none() {
                    self.status = Some(format!(" ✗ {} is in no map of {map} ", path.join(".")));
                }
            }
        }
        made
    }

    /// A column made from a map, made again from what was read: a key column (also of
    /// a key column, for a nested key) or a `map.…` column. Named `name`.
    pub(crate) fn made_column(&mut self, name: &str) -> Option<Column> {
        if let Some((map, keys)) = self.maps.rest.get(name).cloned() {
            let read = self.read_named(&map)?;
            let at: Vec<usize> = keys
                .iter()
                .filter_map(|k| read.keys.iter().position(|(key, _)| key == k))
                .collect();
            return Some(rest_column(name, &read, &at));
        }
        let (parent, key) = self.key_columns.get(name).cloned()?;
        let column = match self.read_named(&parent) {
            Some(read) => match read.column(&key) {
                Some(column) => Some(column.clone()),
                None if read.by_data => self.map_text(&parent).map(|t| read::read_one(&t, &key)),
                None => None,
            },
            // A key column that is not in the table: read it from its own map.
            None => {
                let outer = self.made_column(&parent)?;
                let text = outer.str().ok()?.clone();
                let read = Arc::new(read::read(&text));
                self.maps.reads.insert(parent.clone(), read.clone());
                match read.column(&key) {
                    Some(column) => Some(column.clone()),
                    None if read.by_data => Some(read::read_one(&text, &key)),
                    None => None,
                }
            }
        }?;
        Some(column.with_name(name.into()))
    }

    /// How many characters at the start of a column's name are its map's part
    /// (`details.` in `details.channel`), drawn dim and cut first in the header. `None`
    /// for a column that was not made from a map.
    pub fn folder_part(&self, col: usize) -> Option<usize> {
        if self.groupby.active {
            return None;
        }
        let name = self.headers.get(col)?;
        let parent = match self.key_columns.get(name) {
            Some((parent, _)) => parent,
            None => &self.maps.rest.get(name)?.0,
        };
        let rest = name.strip_prefix(parent.as_str())?;
        let dot = usize::from(rest.starts_with('.'));
        Some(parent.chars().count() + dot)
    }

    /// Where the column `name` comes from ([`super::Origin`]): a column of the query, a
    /// key of one of its maps (through the key columns it was made from, for a nested
    /// key), or made here: a `map.…` column, a column `L` made, a key of one of those.
    pub fn origin(&self, name: &str) -> super::Origin {
        use super::Origin;
        if let Some(carried) = self.carried.get(name) {
            return carried.origin.clone();
        }
        if let Some((map, _)) = self.maps.rest.get(name) {
            return Origin::Made(format!("a map cuadro made of the rare keys of {map}"));
        }
        let Some((parent, key)) = self.key_columns.get(name) else {
            return Origin::Plain;
        };
        match self.origin(parent) {
            Origin::Plain => Origin::Key {
                map: parent.clone(),
                path: vec![key.clone()],
            },
            Origin::Key { map, mut path } => {
                path.push(key.clone());
                Origin::Key { map, path }
            }
            Origin::Made(_) => Origin::Made(format!("a key of {parent}, which cuadro made")),
        }
    }

    /// The name of the column of the key at `path` below the map column `map_col`
    /// (`details` and `["shipping", "method"]`: `details.shipping.method`), once every
    /// key on the way is found. The maps on the way are read and their key columns
    /// named, but nothing is added to the table.
    pub fn key_path_name(&mut self, map_col: usize, path: &[String]) -> Result<String, PathMiss> {
        if self.groupby.active {
            return Err(PathMiss::Grouped);
        }
        let map = self.headers.get(map_col).cloned().unwrap_or_default();
        if !self.is_map_column(map_col) {
            return Err(PathMiss::NotAMap(map));
        }
        let Some(mut read) = self.map_read(map_col, Then::List) else {
            return Err(match &self.maps.job {
                Some(job) => PathMiss::Reading(job.name.clone()),
                None => PathMiss::NotAMap(map),
            });
        };
        let mut parent = self.parent_of(&map);
        for (i, key) in path.iter().enumerate() {
            if i > 0 {
                // The key above is a map in its turn: read it as one.
                let column = match self.df.column(&parent) {
                    Ok(column) => Some(column.clone()),
                    Err(_) => self.made_column(&parent),
                };
                let text = column
                    .filter(super::is_map_column)
                    .and_then(|c| c.str().ok().cloned())
                    .ok_or_else(|| PathMiss::NotAMap(parent.clone()))?;
                read = match self.maps.reads.get(&parent) {
                    Some(read) => read.clone(),
                    None => {
                        let made = Arc::new(read::read(&text));
                        self.maps.reads.insert(parent.clone(), made.clone());
                        made
                    }
                };
            }
            if !read.keys.iter().any(|(k, _)| k == key) {
                return Err(PathMiss::NoKey(super::key_name(&parent, key)));
            }
            let name = self.key_column_name(&parent, key);
            self.key_columns
                .insert(name.clone(), (parent.clone(), key.clone()));
            parent = name;
        }
        Ok(parent)
    }

    /// The column of the key at `path` below the map column `map_col`, made when it is
    /// not yet and shown beside its map when it is folded away or hidden, as a pick on
    /// a closed map does; the cursor stays where it is. What a ctl request that names a
    /// key by its path acts on.
    pub fn key_path_column(&mut self, map_col: usize, path: &[String]) -> Result<usize, PathMiss> {
        let name = self.key_path_name(map_col, path)?;
        if let Some(index) = self.headers.iter().position(|h| *h == name) {
            self.show_key_column(index);
            return Ok(index);
        }
        let column = self
            .made_column(&name)
            .ok_or_else(|| PathMiss::NoKey(name.clone()))?;
        self.add_columns(vec![column], map_col)
            .first()
            .copied()
            .ok_or(PathMiss::NoKey(name))
    }

    /// The keys of the key column `name` that holds maps, over the rows of the view, as
    /// the key list counts them, and whether it is keyed by data; the column need not
    /// be in the table (a nested key named by [`App::key_path_name`]). `None` when it
    /// holds no maps.
    pub fn key_summary(&mut self, name: &str) -> Option<(super::Summary, bool)> {
        let column = match self.df.column(name) {
            Ok(column) => column.clone(),
            Err(_) => self.made_column(name)?,
        };
        if !super::is_map_column(&column) {
            return None;
        }
        let text = column.str().ok()?.clone();
        let read = match self.maps.reads.get(name) {
            Some(read) => read.clone(),
            None => {
                let made = Arc::new(read::read(&text));
                self.maps.reads.insert(name.to_string(), made.clone());
                made
            }
        };
        let ids = self.view_row_ids()?;
        let summary = read.summary(Some(&ids)).or_else(|| {
            let idx = IdxCa::from_vec("rows".into(), ids.clone());
            let taken = text.take(&idx).ok()?;
            Some(super::summarize(taken.into_iter()))
        })?;
        Some((summary, read.by_data))
    }

    /// Shows a key column folded away with its map closed (or hidden) beside its map.
    pub fn show_key_column(&mut self, index: usize) {
        if self.layout.folded.remove(&index) {
            self.layout.rebuild(self.headers.len());
        }
        self.show_column(index);
    }

    /// Opens the map column `col` as the columns of `keys` alone, in that order: what
    /// ctl's `open` with keys does. Every key must be found in the map (the caller
    /// checks); a map keyed by data opens so too, one key at a time.
    pub fn open_keys(&mut self, col: usize, keys: &[String]) {
        let Some(name) = self.headers.get(col).cloned() else {
            return;
        };
        let indexes = self.add_key_columns(col, keys);
        let names: Vec<String> = indexes.iter().map(|&i| self.headers[i].clone()).collect();
        if names.is_empty() {
            return;
        }
        let count = names.len();
        self.fold_into(col, names);
        let word = if count == 1 { "key" } else { "keys" };
        self.status = Some(format!(" ✓ {name}: {count} {word} opened "));
    }

    /// Draws the columns `names` where the map column `col` was, in order, folds the
    /// map away and records the folder.
    fn fold_into(&mut self, col: usize, names: Vec<String>) {
        let name = self.headers[col].clone();
        let keys = names
            .iter()
            .filter(|n| self.key_columns.contains_key(*n))
            .count();
        let on_map = self.state.selected_column() == Some(col);
        let indexes: Vec<usize> = names
            .iter()
            .filter_map(|n| self.headers.iter().position(|h| h == n))
            .collect();
        let mut placed = col;
        for &index in &indexes {
            self.layout.place_after(index, placed);
            self.layout.folded.remove(&index);
            self.layout.hidden.remove(&index);
            placed = index;
        }
        self.layout.folded.insert(col);
        self.layout.pinned.retain(|c| *c != col);
        self.layout.rebuild(self.headers.len());
        if on_map {
            if let Some(&first) = indexes.first() {
                self.state.select_column(Some(first));
            }
        }
        self.clear_selection();
        self.maps.folders.push(Folder {
            map: name,
            columns: names,
            keys,
        });
    }

    /// The values of the key at `path` of the map column `map`, over the rows of the
    /// view, as text, each once (an empty cell as `None`), in a column typed as the
    /// reader types a key: what `D` compares with when another tab's key column asks
    /// for this key. A key column of this table with that origin is used as it is;
    /// otherwise the key is read from the map's text, and nothing is added here.
    /// `Err` says what this table lacks: the map, or the key in every row.
    pub fn path_values(&self, map: &str, path: &[String]) -> Result<Series, String> {
        let wanted = super::Origin::Key {
            map: map.to_string(),
            path: path.to_vec(),
        };
        let made = self
            .headers
            .iter()
            .find(|h| self.is_key_column(h) && self.origin(h) == wanted);
        if let Some(column) = made.and_then(|h| self.view.column(h).ok()) {
            return Ok(column.as_materialized_series().clone());
        }
        if self.groupby.active {
            return Err(
                "is grouped: its maps are in its rows, not in its groups (q ungroups)".into(),
            );
        }
        let shown = super::key_path_shown(map, path);
        let col = self
            .headers
            .iter()
            .position(|h| h == map)
            .filter(|&c| self.view.column(map).is_ok() && self.is_map_column(c))
            .ok_or_else(|| format!("has no map {map}"))?;
        let read_path = |text: StringChunked| -> Option<Column> {
            let mut text = text;
            let mut column = None;
            for (i, key) in path.iter().enumerate() {
                if i > 0 {
                    text = column
                        .as_ref()
                        .and_then(|c: &Column| c.str().ok().cloned())?;
                }
                column = Some(read::read_one(&text, key));
            }
            column
        };
        let view_text = self.view.get_columns()[col].str().ok().cloned();
        let values = view_text
            .and_then(read_path)
            .ok_or_else(|| format!("has no key {shown}"))?;
        if values.null_count() == values.len() {
            // None in the view: is the key anywhere in the table?
            let anywhere = self
                .df
                .column(map)
                .ok()
                .and_then(|c| c.str().ok().cloned())
                .and_then(read_path)
                .is_some_and(|c| c.null_count() < c.len());
            if !anywhere {
                return Err(format!("has no key {shown}"));
            }
        }
        Ok(values.as_materialized_series().clone())
    }
}

/// Why a key path names no column that can be made ([`App::key_path_name`]).
#[derive(Debug, Clone, PartialEq)]
pub enum PathMiss {
    /// A map is being read off the screen's thread: ask again in a moment.
    Reading(String),
    /// This column holds no maps.
    NotAMap(String),
    /// No row of the map has this key (named as its column would be).
    NoKey(String),
    /// The table is grouped: its maps are not in it.
    Grouped,
}

/// The `map.…` column: for each row, a map of only the keys `at` (indexes into
/// `read.keys`), empty where the row has none of them. Numbers are written as numbers,
/// a nested map or list as itself, and any other text as a JSON string.
fn rest_column(name: &str, read: &MapRead, at: &[usize]) -> Column {
    let parts: Vec<(String, Typed)> = at
        .iter()
        .filter_map(|&i| {
            let key = serde_json::to_string(&read.keys[i].0).ok()?;
            Some((key, Typed::of(read.columns.get(i)?)?))
        })
        .collect();
    let rows: Vec<Option<String>> = (0..read.rows)
        .into_par_iter()
        .map(|row| {
            let mut out = String::new();
            for (key, values) in &parts {
                let Some(value) = values.json(row) else {
                    continue;
                };
                out.push(if out.is_empty() { '{' } else { ',' });
                out.push_str(key);
                out.push(':');
                out.push_str(&value);
            }
            (!out.is_empty()).then(|| {
                out.push('}');
                out
            })
        })
        .collect();
    Column::new(name.into(), rows)
}

/// A key column, by the type the reader gave it.
enum Typed<'a> {
    Whole(&'a Int64Chunked),
    Unsigned(&'a UInt64Chunked),
    Decimal(&'a Float64Chunked),
    Flag(&'a BooleanChunked),
    Text(&'a StringChunked),
}

impl<'a> Typed<'a> {
    fn of(column: &'a Column) -> Option<Typed<'a>> {
        let series = column.as_materialized_series();
        Some(match series.dtype() {
            DataType::Int64 => Typed::Whole(series.i64().ok()?),
            DataType::UInt64 => Typed::Unsigned(series.u64().ok()?),
            DataType::Float64 => Typed::Decimal(series.f64().ok()?),
            DataType::Boolean => Typed::Flag(series.bool().ok()?),
            _ => Typed::Text(series.str().ok()?),
        })
    }

    /// The value of `row` as JSON: a nested map or list as itself, other text quoted.
    fn json(&self, row: usize) -> Option<String> {
        Some(match self {
            Typed::Whole(ca) => ca.get(row)?.to_string(),
            Typed::Unsigned(ca) => ca.get(row)?.to_string(),
            Typed::Decimal(ca) => read::float_text(ca.get(row)?),
            Typed::Flag(ca) => ca.get(row)?.to_string(),
            Typed::Text(ca) => {
                let text = ca.get(row)?;
                let nested = text.starts_with('{') || text.starts_with('[');
                if nested && serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
                    text.to_string()
                } else {
                    serde_json::to_string(text).ok()?
                }
            }
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// Twelve orders of a made-up shop. `details` has channel, items and total in every
    /// row, a nested `shipping` map in ten, `gift wrap` in four, and two rare keys.
    pub(crate) fn shop() -> App {
        let details = [
            r#"{"channel":"web","items":2,"total":"12.50","shipping":{"method":"post","days":2},"gift wrap":"yes"}"#,
            r#"{"channel":"app","items":1,"total":"8","shipping":{"method":"pickup","days":0}}"#,
            r#"{"channel":"web","items":"3","total":30.1,"shipping":{"method":"post","days":3},"coupon":"SPRING"}"#,
            r#"{"channel":"store","items":5,"total":"99.99","shipping":{"method":"courier","days":1},"gift wrap":"no"}"#,
            r#"{"channel":"web","items":1,"total":"5.25","shipping":{"method":"post","days":2}}"#,
            r#"{"channel":"app","items":4,"total":"41","shipping":{"method":"pickup","days":0}}"#,
            r#"{"channel":"web","items":2,"total":"18.40","shipping":{"method":"post","days":4},"gift wrap":"yes"}"#,
            r#"{"channel":"web","items":1,"total":"7.75","shipping":{"method":"courier","days":1}}"#,
            r#"{"channel":"app","items":6,"total":"120","shipping":{"method":"post","days":2},"gift_note":"Happy birthday"}"#,
            r#"{"channel":"store","items":2,"total":"16","shipping":{"method":"pickup","days":0},"gift wrap":"no"}"#,
            r#"{"channel":"web","items":3,"total":"27.30"}"#,
            "{}",
        ];
        let df = df! {
            "order" => (1..=12i64).collect::<Vec<_>>(),
            "details" => details,
            "customer" => ["ana", "ben", "cai", "dov", "eli", "fay", "gus", "hal", "ida", "jo", "kim", "lu"],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(1));
        app
    }

    /// A key as the event loop takes it, with the step it makes for `U`.
    pub(crate) fn press(app: &mut App, c: char) {
        let modifiers = if c == 'r' {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        crate::events::dispatch_viewer_key(app, &KeyEvent::new(KeyCode::Char(c), modifiers));
        app.checkpoint();
    }

    pub(crate) fn shown(app: &App) -> Vec<&str> {
        app.layout
            .display()
            .iter()
            .map(|&c| app.headers[c].as_str())
            .collect()
    }

    pub(crate) fn at(app: &App, name: &str) -> usize {
        app.headers.iter().position(|h| h == name).unwrap()
    }

    pub(crate) fn go_to(app: &mut App, name: &str) {
        let col = at(app, name);
        app.state.select_column(Some(col));
    }

    #[test]
    fn a_save_writes_what_is_shown_open_keys_by_their_path_a_closed_map_as_its_text() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("out.csv");
        let mut app = shop();
        press(&mut app, '(');
        app.export_view(path.to_str().unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.lines().next(),
            Some(
                r#"order,details.channel,details.items,details.total,details.shipping,"details[""gift wrap""]",details.…,customer"#
            )
        );
        assert!(text.lines().nth(1).unwrap().starts_with("1,web,2,12.5,"));
        // Closed, the map is its JSON text again, and its key columns are not written.
        let col = at(&app, "details.total");
        app.close_map(col);
        app.export_view(path.to_str().unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().next(), Some("order,details,customer"));
        assert!(text
            .lines()
            .nth(1)
            .unwrap()
            .contains(r#""{""channel"":""web"""#));
    }

    #[test]
    fn open_puts_the_common_keys_in_the_maps_place_most_common_first() {
        let mut app = shop();
        press(&mut app, '(');
        assert_eq!(
            shown(&app),
            [
                "order",
                "details.channel",
                "details.items",
                "details.total",
                "details.shipping",
                r#"details["gift wrap"]"#,
                "details.…",
                "customer"
            ]
        );
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ details: 5 keys opened, 2 more in details.… ")
        );
        // The cursor was on the map: it is on its first key.
        assert_eq!(
            app.state.selected_column(),
            Some(at(&app, "details.channel"))
        );
        // The map is folded away, not hidden.
        assert!(app.layout.hidden.is_empty());
        assert!(app.column_counter().ends_with("/8"));
        // Types over every row: decimal text is a number, a nested map is text.
        let dtype = |app: &App, name: &str| app.view.column(name).unwrap().dtype().clone();
        assert_eq!(dtype(&app, "details.items"), DataType::Int64);
        assert_eq!(dtype(&app, "details.total"), DataType::Float64);
        assert_eq!(dtype(&app, "details.shipping"), DataType::String);
        // The rare keys are one smaller map; a row without them is empty.
        let rest = at(&app, "details.…");
        assert_eq!(
            app.cell_value(2, rest),
            Some(Some(r#"{"coupon":"SPRING"}"#.to_string()))
        );
        assert_eq!(app.cell_value(0, rest), Some(None));
        // The empty map has empty cells.
        assert_eq!(app.cell_value(11, at(&app, "details.channel")), Some(None));
        // The header draws the map's part dim.
        assert_eq!(app.folder_part(at(&app, "details.channel")), Some(8));
        assert_eq!(
            app.folder_part(at(&app, r#"details["gift wrap"]"#)),
            Some(7)
        );
        assert_eq!(app.folder_part(rest), Some(8));
        assert_eq!(app.folder_part(0), None);
    }

    #[test]
    fn close_puts_the_map_back_and_keeps_a_filter_on_a_key() {
        let mut app = shop();
        press(&mut app, '(');
        let columns = app.headers.len();
        app.add_filter("details.channel", "= web").unwrap();
        app.checkpoint();
        assert_eq!(app.view.height(), 6);
        go_to(&mut app, "details.total");
        press(&mut app, ')');
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        assert_eq!(app.status.as_deref(), Some(" ✓ details closed "));
        assert_eq!(app.state.selected_column(), Some(1));
        // The filter still applies, by its name.
        assert_eq!(app.view.height(), 6);
        assert_eq!(app.filter.filters[0].0, "details.channel");
        // Opened again: the same columns, nothing read or made again.
        press(&mut app, '(');
        assert_eq!(app.headers.len(), columns);
        assert_eq!(shown(&app).len(), 8);
        // `)` on a column that is no key of an open map says so.
        go_to(&mut app, "customer");
        press(&mut app, ')');
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("not a key of an open map"));
    }

    #[test]
    fn open_and_close_are_one_step_each_for_undo_and_redo() {
        let mut app = shop();
        press(&mut app, '(');
        go_to(&mut app, "details.items");
        press(&mut app, ')');
        press(&mut app, 'U');
        assert_eq!(app.status.as_deref(), Some(" ✓ undid: close details "));
        assert_eq!(shown(&app).len(), 8);
        press(&mut app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: open details (5 keys) ")
        );
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        assert_eq!(app.headers.len(), 3);
        assert!(app.maps.folders.is_empty());
        press(&mut app, 'r');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ redid: open details (5 keys) ")
        );
        assert_eq!(shown(&app).len(), 8);
        assert_eq!(
            app.view.column("details.total").unwrap().dtype(),
            &DataType::Float64
        );
        let rest = at(&app, "details.…");
        assert_eq!(
            app.cell_value(8, rest),
            Some(Some(r#"{"gift_note":"Happy birthday"}"#.to_string()))
        );
        assert_eq!(app.maps.folders.len(), 1);
    }

    #[test]
    fn a_key_that_holds_maps_opens_one_level_deeper_and_closes_alone() {
        let mut app = shop();
        press(&mut app, '(');
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        assert_eq!(
            &shown(&app)[1..7],
            [
                "details.channel",
                "details.items",
                "details.total",
                "details.shipping.days",
                "details.shipping.method",
                r#"details["gift wrap"]"#,
            ]
        );
        assert_eq!(
            app.view.column("details.shipping.days").unwrap().dtype(),
            &DataType::Int64
        );
        assert_eq!(app.folder_part(at(&app, "details.shipping.days")), Some(17));
        // `)` closes the nearest map: shipping.
        go_to(&mut app, "details.shipping.method");
        press(&mut app, ')');
        assert!(shown(&app).contains(&"details.shipping"));
        assert!(!shown(&app).contains(&"details.shipping.method"));
        // Open it again, then `)` on a key of details closes both.
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        go_to(&mut app, "details.channel");
        press(&mut app, ')');
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        assert!(app.maps.folders.is_empty());
        // Opened again, shipping comes back closed.
        go_to(&mut app, "details");
        press(&mut app, '(');
        assert!(shown(&app).contains(&"details.shipping"));
        press(&mut app, 'U');
        press(&mut app, 'U');
        assert_eq!(app.status.as_deref(), Some(" ✓ undid: close details "));
        assert!(shown(&app).contains(&"details.shipping.method"));
    }

    #[test]
    fn the_rest_column_opens_its_keys_under_the_map() {
        let mut app = shop();
        press(&mut app, '(');
        go_to(&mut app, "details.…");
        press(&mut app, '(');
        assert_eq!(&shown(&app)[6..8], ["details.coupon", "details.gift_note"]);
        assert!(!shown(&app).contains(&"details.…"));
        assert_eq!(app.status.as_deref(), Some(" ✓ details.…: 2 keys opened "));
        // `)` on one of them closes the `…` folder only.
        press(&mut app, ')');
        assert!(shown(&app).contains(&"details.…"));
        assert!(shown(&app).contains(&"details.channel"));
    }

    #[test]
    fn json_inside_text_opens_like_a_nested_map() {
        let df = df! {
            "order" => [1i64, 2],
            "meta" => [
                r#"{"source":"{\"site\":\"shop\",\"page\":3}"}"#,
                r#"{"source":"{\"site\":\"blog\",\"page\":7}"}"#,
            ],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(1));
        press(&mut app, '(');
        assert_eq!(shown(&app), ["order", "meta.source"]);
        press(&mut app, '(');
        assert_eq!(
            shown(&app),
            ["order", "meta.source.page", "meta.source.site"]
        );
        assert_eq!(
            app.view.column("meta.source.page").unwrap().dtype(),
            &DataType::Int64
        );
    }

    #[test]
    fn what_is_not_a_map_or_is_keyed_by_data_does_not_open() {
        let mut app = shop();
        go_to(&mut app, "customer");
        press(&mut app, '(');
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("customer holds no maps"));
        let maps: Vec<String> = (0..40)
            .map(|i| format!(r#"{{"P-{:04}":{},"P-{:04}":1}}"#, i, i % 3 + 1, i + 100))
            .collect();
        let df = df!("qty_by_product" => maps).unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        press(&mut app, '(');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ qty_by_product has 80 keys, keyed by data: L opens it as rows ")
        );
        assert!(app.history_is_empty());
        // One of its keys is still a column on demand, through the key list.
        press(&mut app, 'u');
        assert_eq!(app.mode, Mode::MapKeys);
        press(&mut app, 'c');
        assert_eq!(app.headers.len(), 2);
        assert_eq!(app.headers[1], "qty_by_product.P-0000");
    }

    #[test]
    fn a_real_column_named_like_a_key_is_not_taken_for_it() {
        let df = df! {
            "attrs" => [r#"{"plan":"pro"}"#, r#"{"plan":"team"}"#],
            "attrs.plan" => ["typed by hand", "also by hand"],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        let col = app.add_key_column(0, "plan").unwrap();
        assert_eq!(app.headers[col], r#"attrs["plan"]"#);
        assert_eq!(app.cell_value(0, col), Some(Some("pro".to_string())));
        assert_eq!(
            app.cell_value(0, 1),
            Some(Some("typed by hand".to_string()))
        );
        // Asked again, the key's own column is the one.
        assert_eq!(app.add_key_column(0, "plan"), Some(col));
        assert_eq!(app.headers.len(), 3);
    }

    #[test]
    fn several_keys_made_columns_come_in_list_order_and_are_one_named_step() {
        let mut app = shop();
        press(&mut app, 'u');
        // channel, items, total are the first three keys of the list.
        for c in [' ', 'j', ' ', 'j', ' ', 'c'] {
            press(&mut app, c);
        }
        assert_eq!(
            &shown(&app)[1..5],
            [
                "details",
                "details.channel",
                "details.items",
                "details.total"
            ]
        );
        press(&mut app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: columns details.channel, details.items and details.total ")
        );
    }

    #[test]
    fn c_in_the_value_viewer_makes_a_nested_key_a_column() {
        let mut app = shop();
        crate::events::dispatch_viewer_key(
            &mut app,
            &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        assert_eq!(app.mode, Mode::ValueView);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| crate::ui::ui(frame, &mut app, frame.area()))
            .unwrap();
        // The lines, alphabetical: channel, gift wrap, items, shipping, its days and
        // method, total. `j` five times is on shipping.method.
        for _ in 0..5 {
            press(&mut app, 'j');
        }
        press(&mut app, 'c');
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ details.shipping.method is now a column ")
        );
        assert_eq!(app.headers.len(), 4);
        assert_eq!(shown(&app)[2], "details.shipping.method");
        assert_eq!(app.cell_value(1, 3), Some(Some("pickup".to_string())));
        // The map on the way is read, not added.
        assert!(app.maps.reads.contains_key("details.shipping"));
        // Its column is the one `(` then opens.
        go_to(&mut app, "details");
        press(&mut app, '(');
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        assert_eq!(app.headers.len(), 3 + 1 + 6 + 1);
    }

    #[test]
    fn a_large_map_is_read_off_the_screens_thread_and_then_opened() {
        let mut app = shop();
        app.maps.background_from = 0;
        press(&mut app, '(');
        assert_eq!(app.status.as_deref(), Some(" reading details… "));
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        let start = std::time::Instant::now();
        while !app.maps_tick() {
            assert!(start.elapsed().as_secs() < 10, "the read never came in");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.status.as_deref().unwrap().contains("5 keys opened"));
        assert_eq!(shown(&app).len(), 8);
        press(&mut app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: open details (5 keys) ")
        );
    }

    /// Takes in every read running off the screen's thread, and what waits for it.
    fn wait_for_reads(app: &mut App) {
        let start = std::time::Instant::now();
        while app.maps.job.is_some() {
            assert!(start.elapsed().as_secs() < 10, "the read never came in");
            app.maps_tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_read_that_lands_after_its_map_was_closed_opens_nothing() {
        let mut app = shop();
        app.maps.background_from = 0;
        press(&mut app, '(');
        wait_for_reads(&mut app);
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        assert_eq!(app.status.as_deref(), Some(" reading details.shipping… "));
        go_to(&mut app, "details.channel");
        press(&mut app, ')');
        wait_for_reads(&mut app);
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        assert!(app.maps.folders.is_empty());
        assert!(app.maps.waiting.is_empty());
        assert_eq!(app.status.as_deref(), Some(" ✓ details closed "));
        // A hidden map is not drawn either: what was asked of it is dropped.
        let mut app = shop();
        app.maps.background_from = 0;
        press(&mut app, '(');
        press(&mut app, 'H');
        wait_for_reads(&mut app);
        assert!(app.maps.folders.is_empty());
        assert!(app.maps.reads.contains_key("details"));
    }

    #[test]
    fn open_waits_for_a_read_the_column_list_started_and_then_opens() {
        let df = df! {
            "a" => [r#"{"x":1}"#, r#"{"x":2}"#],
            "b" => [r#"{"y":1}"#, r#"{"y":2}"#],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.maps.background_from = 0;
        app.open_columns_list();
        assert_eq!(app.maps.job.as_ref().map(|j| j.name.as_str()), Some("a"));
        app.mode = Mode::Normal;
        app.state.select_column(Some(1));
        press(&mut app, '(');
        assert_eq!(app.status.as_deref(), Some(" reading b… "));
        wait_for_reads(&mut app);
        assert_eq!(shown(&app), ["a", "b.y"]);
        assert_eq!(app.status.as_deref(), Some(" ✓ b: 1 key opened "));
    }

    #[test]
    fn what_is_asked_of_a_map_while_it_is_read_is_done_in_order() {
        let mut app = shop();
        app.maps.background_from = 0;
        press(&mut app, '(');
        press(&mut app, 'u');
        wait_for_reads(&mut app);
        assert_eq!(app.maps.folders.len(), 1);
        assert_eq!(app.mode, Mode::MapKeys);
    }

    #[test]
    fn a_map_open_already_or_folded_away_does_not_open_again() {
        let mut app = shop();
        press(&mut app, '(');
        // Only a bug or a remote control puts the cursor on the folded map.
        app.state.select_column(Some(1));
        press(&mut app, '(');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ details is open already: ) on one of its keys closes it ")
        );
        assert_eq!(app.maps.folders.len(), 1);
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        go_to(&mut app, "details.channel");
        press(&mut app, ')');
        go_to(&mut app, "details.shipping");
        press(&mut app, '(');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ details.shipping is not on screen: its map is closed ")
        );
        assert!(app.maps.folders.is_empty());
    }

    #[test]
    fn a_key_column_hidden_then_folded_is_not_counted_as_hidden() {
        let mut app = shop();
        press(&mut app, '(');
        go_to(&mut app, "details.items");
        press(&mut app, 'H');
        assert!(app.column_counter().ends_with("· 1 hidden"));
        go_to(&mut app, "details.total");
        press(&mut app, ')');
        assert!(!app.column_counter().contains("hidden"));
        app.show_all_columns();
        assert_eq!(app.status.as_deref(), Some(" No column is hidden "));
        assert_eq!(shown(&app), ["order", "details", "customer"]);
    }

    #[test]
    fn a_key_named_like_the_rest_column_is_quoted() {
        let mut rows: Vec<String> = (0..20).map(|i| format!(r#"{{"a":{i},"…":"x"}}"#)).collect();
        rows.push(r#"{"a":1,"z":"rare"}"#.to_string());
        let df = df!("m" => rows).unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        press(&mut app, '(');
        assert_eq!(shown(&app), ["m.a", r#"m["…"]"#, "m.…"]);
        assert_eq!(app.headers.len(), app.df.width());
        assert_eq!(
            app.cell_value(0, at(&app, r#"m["…"]"#)),
            Some(Some("x".into()))
        );
        assert_eq!(
            app.cell_value(20, at(&app, "m.…")),
            Some(Some(r#"{"z":"rare"}"#.into()))
        );
    }

    #[test]
    fn a_record_with_few_keys_opens_even_when_its_keys_hold_digits() {
        let df = df!("latency" => [r#"{"p50":12,"p90":40,"p99":95}"#, r#"{"p50":10,"p90":33,"p99":80}"#]).unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        press(&mut app, '(');
        assert_eq!(app.status.as_deref(), Some(" ✓ latency: 3 keys opened "));
    }

    #[test]
    fn a_key_always_null_or_empty_is_in_the_key_list_and_not_opened() {
        let df = df! {
            "details" => [
                r#"{"channel":"web","coupon":null}"#,
                r#"{"channel":"app","coupon":""}"#,
                r#"{"channel":"web","coupon":null}"#,
            ],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        press(&mut app, 'u');
        let (markdown, keys) = app.map_keys.as_ref().unwrap().markdown();
        assert_eq!(keys, 2);
        assert!(
            markdown.contains("| coupon | text | 0 | 0.0% | 0 |"),
            "{markdown}"
        );
        assert!(
            markdown.contains("| channel | text | 3 | 100.0% | 2 | web (2) |"),
            "{markdown}"
        );
        press(&mut app, 'q');
        press(&mut app, '(');
        assert_eq!(shown(&app), ["details.channel"]);
        assert_eq!(app.status.as_deref(), Some(" ✓ details: 1 key opened "));
    }

    /// Opening 100,000 maps of 150 keys, read and drawn as columns (the design's limit:
    /// 2 s in a release build).
    /// `cargo test --release maps_open_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn maps_open_timing() {
        let rows = 100_000;
        let names: Vec<String> = (0..150)
            .map(|i| {
                format!(
                    "field_{}{}",
                    (b'a' + i / 26) as char,
                    (b'a' + i % 26) as char
                )
            })
            .collect();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let words = ["red", "blue", "boxed", "loose", "small", "large"];
        let maps: Vec<String> = (0..rows)
            .map(|_| {
                let mut s = String::from("{");
                for (i, name) in names.iter().enumerate() {
                    // 80% of the keys in every row, the rest in one row of ten.
                    if i >= 120 && next() % 10 != 0 {
                        continue;
                    }
                    if s.len() > 1 {
                        s.push(',');
                    }
                    let v = next();
                    match i % 3 {
                        0 => s.push_str(&format!("\"{name}\":{}", v % 1000)),
                        1 => s.push_str(&format!("\"{name}\":\"{}.{:02}\"", v % 1000, v % 100)),
                        _ => s.push_str(&format!("\"{name}\":\"{}\"", words[(v % 6) as usize])),
                    }
                }
                s.push('}');
                s
            })
            .collect();
        let df = df!("order" => (0..rows as i64).collect::<Vec<_>>(), "details" => maps).unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.maps.background_from = usize::MAX;
        let start = std::time::Instant::now();
        app.open_map(1);
        let seconds = start.elapsed().as_secs_f64();
        let read = app.maps.reads.get("details").unwrap();
        println!(
            "opened {rows} rows x {} keys in {seconds:.3} s: {}",
            read.keys.len(),
            app.status.as_deref().unwrap_or("")
        );
        assert_eq!(read.keys.len(), 150);
        assert_eq!(app.maps.folders[0].keys, 30);
        assert!(seconds < 2.0, "{seconds:.3} s");
    }
}
