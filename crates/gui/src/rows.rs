//! List models kept across renders. `App::render` runs after every event, a streamed key or
//! click from the service included, and builds every list again. Giving Slint a new model each
//! time makes it rebuild the list's elements, so a click whose press and release straddle a
//! render is lost (a device in the list didn't select when clicked with a mouse the service
//! streams). Here each list keeps one `VecModel`, updated in place: only the rows that differ
//! change, and an unchanged list is the same model, so a struct holding it compares equal.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};

/// One model per list, by a name unique to the place that fills it, and for a list inside a row
/// of another list, that row's index too: rows never share a model.
#[derive(Default)]
pub struct Rows(RefCell<HashMap<Key, Rc<dyn Any>>>);

/// A list's name, and its row in the outer list (0 for a list of its own).
type Key = (&'static str, usize);

impl std::fmt::Debug for Rows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Rows").field(&self.0.borrow().len()).finish()
    }
}

impl Rows {
    /// The list named `key`, now holding `rows`.
    pub fn get<T: Clone + PartialEq + 'static>(
        &self,
        key: &'static str,
        rows: Vec<T>,
    ) -> ModelRc<T> {
        self.nth(key, 0, rows)
    }

    /// The list named `key` in row `n` of its outer list, now holding `rows`.
    pub fn nth<T: Clone + PartialEq + 'static>(
        &self,
        key: &'static str,
        n: usize,
        rows: Vec<T>,
    ) -> ModelRc<T> {
        let mut map = self.0.borrow_mut();
        let model = match map.get(&(key, n)).cloned().map(Rc::downcast::<VecModel<T>>) {
            Some(Ok(m)) => m,
            // New, or the name was used for another row type: a model of its own.
            _ => {
                let m = Rc::new(VecModel::<T>::default());
                map.insert((key, n), m.clone());
                m
            }
        };
        sync(&model, rows);
        ModelRc::from(model)
    }
}

/// Makes `model` hold `rows`, touching only the rows that differ.
fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    let n = rows.len();
    for (i, row) in rows.into_iter().enumerate() {
        if i >= model.row_count() {
            model.push(row);
        } else if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
    while model.row_count() > n {
        model.remove(model.row_count() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_keeps_its_model_and_changes_only_what_differs() {
        let rows = Rows::default();
        let a = rows.get("list", vec![1, 2, 3]);
        let b = rows.get("list", vec![1, 5, 3, 4]);
        assert_eq!(a, b, "the same model");
        assert_eq!(b.iter().collect::<Vec<_>>(), [1, 5, 3, 4]);
        let c = rows.get("list", vec![1]);
        assert_eq!(c.iter().collect::<Vec<_>>(), [1]);
        assert_ne!(rows.get("other", vec![1]), c, "another name, another model");
        // The same name with another row type gets a model of its own.
        let s = rows.get("list", vec!["x".to_owned()]);
        assert_eq!(s.row_count(), 1);
        // Lists inside the rows of another list: one model per row.
        let r0 = rows.nth("inner", 0, vec![1, 2]);
        let r1 = rows.nth("inner", 1, vec![3]);
        assert_ne!(r0, r1);
        assert_eq!(r0.iter().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(rows.nth("inner", 1, vec![3, 4]), r1);
    }
}
