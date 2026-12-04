use super::Source;

#[derive(Default)]
pub(super) struct History {
    back: Vec<Source>,
    forward: Vec<Source>,
}

impl History {
    pub fn visit(&mut self, current: &Source, next: &Source) {
        if current == next {
            return;
        }
        self.back.push(current.clone());
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.forward.clear();
    }
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
    pub fn step(&mut self, current: &Source, backwards: bool) -> Option<Source> {
        let (from, to) = if backwards {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let next = from.pop()?;
        to.push(current.clone());
        Some(next)
    }
    pub fn remap(&mut self, mut map: impl FnMut(&Source) -> Option<Source>) {
        for source in self.back.iter_mut().chain(self.forward.iter_mut()) {
            if let Some(next) = map(source) {
                *source = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(path: &str) -> Source {
        Source::Files(path.into())
    }
    #[test]
    fn history_ignores_refresh_and_discards_forward_on_new_visit() {
        let (a, b, c) = (folder("/a"), folder("/b"), Source::Fixed(None));
        let mut history = History::default();
        history.visit(&a, &a);
        assert!(!history.can_back());
        history.visit(&a, &b);
        history.visit(&b, &c);
        assert!(history.step(&c, true) == Some(b.clone()));
        assert!(history.step(&b, true) == Some(a.clone()));
        assert!(history.step(&a, false) == Some(b.clone()));
        history.visit(&b, &folder("/d"));
        assert!(!history.can_forward());
        history.remap(|s| (s == &b).then(|| folder("/new")));
        assert!(history.step(&folder("/d"), true) == Some(folder("/new")));
    }
}
