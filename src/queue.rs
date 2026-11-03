//! A single playback queue with repeat and shuffle.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Off,
    One,
    All,
}

impl RepeatMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::One => "one",
            Self::All => "all",
        }
    }

    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Off, Self::One, Self::All];
        let index = all.iter().position(|mode| *mode == self).unwrap_or(0);
        let next = index as i32 + dir.signum();
        all[next.clamp(0, all.len() as i32 - 1) as usize]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advance {
    Play(PathBuf),
    Restart,
    Stop,
}

#[derive(Debug, Clone)]
pub struct Queue {
    items: Vec<PathBuf>,
    cursor: usize,
    current: Option<usize>,
    repeat: RepeatMode,
    shuffle: bool,
    order: Vec<usize>,
}

impl Queue {
    pub fn new(repeat: RepeatMode) -> Self {
        Self {
            items: Vec::new(),
            cursor: 0,
            current: None,
            repeat,
            shuffle: false,
            order: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::One,
            RepeatMode::One => RepeatMode::All,
            RepeatMode::All => RepeatMode::Off,
        };
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.rebuild_order();
    }

    pub fn add(&mut self, path: PathBuf) -> usize {
        self.items.push(path);
        let index = self.items.len() - 1;
        self.rebuild_order();
        index
    }

    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.cursor = index;
        }
    }

    pub fn activate_cursor(&mut self) -> Option<PathBuf> {
        if self.items.is_empty() {
            return None;
        }
        self.current = Some(self.cursor);
        self.items.get(self.cursor).cloned()
    }

    pub fn remove_cursor(&mut self) -> Option<Removed> {
        self.remove_at(self.cursor)
    }

    pub fn remove_at(&mut self, index: usize) -> Option<Removed> {
        if index >= self.items.len() {
            return None;
        }
        let path = self.items.remove(index);
        let was_current = self.current == Some(index);
        if let Some(current) = self.current {
            if current == index {
                self.current = None;
            } else if current > index {
                self.current = Some(current - 1);
            }
        }
        if self.items.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.items.len() {
            self.cursor = self.items.len() - 1;
        } else if self.cursor > index {
            self.cursor -= 1;
        }
        self.rebuild_order();
        Some(Removed { path, was_current })
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }
        let target =
            (self.cursor as isize + delta).clamp(0, self.items.len() as isize - 1) as usize;
        self.cursor = target;
    }

    pub fn reorder_cursor(&mut self, delta: isize) {
        if self.items.len() < 2 {
            return;
        }
        let from = self.cursor;
        let to = (from as isize + delta).clamp(0, self.items.len() as isize - 1) as usize;
        if from == to {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.current = self.current.map(|current| remap_index(current, from, to));
        self.cursor = to;
        self.rebuild_order();
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.cursor = 0;
        self.current = None;
    }

    pub fn play_path(&mut self, path: &Path) -> PathBuf {
        if let Some(index) = self.items.iter().position(|item| item == path) {
            self.cursor = index;
            self.current = Some(index);
            return self.items[index].clone();
        }
        let index = self.add(path.to_path_buf());
        self.cursor = index;
        self.current = Some(index);
        self.items[index].clone()
    }

    pub fn on_ended(&mut self) -> Advance {
        if self.repeat == RepeatMode::One && self.current.is_some() {
            return Advance::Restart;
        }
        self.skip(1)
    }

    pub fn skip(&mut self, dir: i32) -> Advance {
        if self.items.is_empty() || dir == 0 {
            return Advance::Stop;
        }
        let Some(pos) = self.order_position() else {
            return self.play_order_index(0);
        };
        let next = pos as i32 + dir.signum();
        if (0..self.order.len() as i32).contains(&next) {
            self.play_order_index(next as usize)
        } else if self.repeat == RepeatMode::All && !self.order.is_empty() {
            let index = if dir > 0 { 0 } else { self.order.len() - 1 };
            self.play_order_index(index)
        } else {
            Advance::Stop
        }
    }

    fn play_order_index(&mut self, order_index: usize) -> Advance {
        let Some(&index) = self.order.get(order_index) else {
            return Advance::Stop;
        };
        self.current = Some(index);
        self.cursor = index;
        self.items
            .get(index)
            .cloned()
            .map(Advance::Play)
            .unwrap_or(Advance::Stop)
    }

    fn order_position(&self) -> Option<usize> {
        let current = self.current?;
        self.order.iter().position(|index| *index == current)
    }

    fn rebuild_order(&mut self) {
        self.order = (0..self.items.len()).collect();
        if self.shuffle && self.order.len() > 1 {
            shuffle(&mut self.order);
            if let Some(current) = self.current {
                if let Some(pos) = self.order.iter().position(|index| *index == current) {
                    self.order.swap(0, pos);
                }
            }
        }
    }
}

pub struct Removed {
    pub path: PathBuf,
    pub was_current: bool,
}

fn remap_index(current: usize, from: usize, to: usize) -> usize {
    if current == from {
        to
    } else if from < to && current > from && current <= to {
        current - 1
    } else if to < from && current >= to && current < from {
        current + 1
    } else {
        current
    }
}

fn shuffle(order: &mut [usize]) {
    let mut state = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    for index in (1..order.len()).rev() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let swap = (state as usize) % (index + 1);
        order.swap(index, swap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn next_stops_at_the_end_until_repeat_all() {
        let mut queue = Queue::new(RepeatMode::Off);
        queue.add(path("a"));
        queue.add(path("b"));
        assert!(queue.activate_cursor().is_some());
        assert!(matches!(queue.skip(1), Advance::Play(path) if path.ends_with("b")));
        assert_eq!(queue.skip(1), Advance::Stop);
        queue.set_repeat(RepeatMode::All);
        assert!(matches!(queue.skip(1), Advance::Play(path) if path.ends_with("a")));
    }

    #[test]
    fn repeat_one_restarts_only_when_playback_ends() {
        let mut queue = Queue::new(RepeatMode::One);
        queue.add(path("a"));
        queue.add(path("b"));
        queue.activate_cursor();
        assert_eq!(queue.on_ended(), Advance::Restart);
        assert!(matches!(queue.skip(1), Advance::Play(path) if path.ends_with("b")));
    }

    #[test]
    fn reorder_keeps_the_current_item() {
        let mut queue = Queue::new(RepeatMode::Off);
        queue.add(path("a"));
        queue.add(path("b"));
        queue.add(path("c"));
        queue.select(0);
        queue.activate_cursor();
        queue.reorder_cursor(2);
        assert_eq!(queue.items()[2], path("a"));
        assert_eq!(queue.current(), Some(2));
    }

    #[test]
    fn shuffle_keeps_every_item() {
        let mut queue = Queue::new(RepeatMode::Off);
        queue.add(path("a"));
        queue.add(path("b"));
        queue.add(path("c"));
        queue.toggle_shuffle();
        assert_eq!(queue.len(), 3);
        let mut order = queue.items().to_vec();
        order.sort();
        assert_eq!(order, vec![path("a"), path("b"), path("c")]);
    }
}
