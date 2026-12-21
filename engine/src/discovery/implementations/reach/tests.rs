use super::super::{tests::index, wanted};
use super::*;

/// An index already loaded, with the number of reads allowed before the time runs out.
struct Loaded {
    index: Index,
    reads: usize,
}

impl Load for Loaded {
    fn index(&self) -> &Index {
        &self.index
    }

    fn ensure(&mut self, _: &[Needs], _: &[String]) -> Result<bool, String> {
        if self.reads == 0 {
            return Ok(false);
        }
        self.reads -= 1;
        Ok(true)
    }
}

const WIDE: Limits = Limits {
    depth: 4,
    nodes: 50,
    steps: 200,
};

fn start() -> Entry {
    Entry::Method(wanted("shop.Store.save(String)").unwrap())
}

#[test]
fn reverse_follows_resolved_calls_and_keeps_the_rest_open() {
    let mut loaded = Loaded {
        index: index(),
        reads: 10,
    };
    let walk = walk(&mut loaded, &start(), Direction::Reverse, WIDE).unwrap();
    assert_eq!(walk["status"], "resolved", "{walk:#}");
    assert_eq!(walk["start"], "shop.Store.save(String)");
    // One resolved call from `app.Use.run(Object)`; the ambiguous and unresolved calls of the
    // same method are open, never steps.
    let steps = walk["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1, "{walk:#}");
    assert_eq!(steps[0]["from"], "app.Use.run(Object)");
    assert_eq!(steps[0]["kind"], "calls");
    assert_eq!(steps[0]["at"]["id"], "c1");
    let open: Vec<&str> = walk["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["status"].as_str().unwrap())
        .collect();
    assert_eq!(open, ["ambiguous", "unresolved"]);
}

#[test]
fn forward_dispatches_to_the_implementation_by_its_clause() {
    let mut loaded = Loaded {
        index: index(),
        reads: 10,
    };
    let walk = walk(&mut loaded, &start(), Direction::Forward, WIDE).unwrap();
    let steps = walk["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1, "{walk:#}");
    assert_eq!(steps[0]["to"], "shop.File.save(String)");
    assert_eq!(steps[0]["kind"], "may-dispatch");
    assert_eq!(steps[0]["at"]["id"], "i2");
    assert_eq!(steps[0]["basis"]["relation"], "implements");
}

#[test]
fn running_out_of_time_is_reported_apart_from_a_bound() {
    let mut none = Loaded {
        index: index(),
        reads: 0,
    };
    let walk_none = walk(&mut none, &start(), Direction::Reverse, WIDE).unwrap();
    assert_eq!(walk_none["status"], "interrupted");
    // Time for the start but not for its first level: the start alone, interrupted.
    let mut one = Loaded {
        index: index(),
        reads: 1,
    };
    let walk_one = walk(&mut one, &start(), Direction::Reverse, WIDE).unwrap();
    assert_eq!(walk_one["status"], "resolved");
    assert_eq!(walk_one["interrupted"], DEADLINE);
    assert!(walk_one.get("truncated").is_none());
    assert_eq!(walk_one["steps"].as_array().unwrap().len(), 0);
}

#[test]
fn open_calls_past_the_step_bound_are_counted() {
    let mut loaded = Loaded {
        index: index(),
        reads: 10,
    };
    let narrow = Limits {
        depth: 4,
        nodes: 50,
        steps: 1,
    };
    let walk = walk(&mut loaded, &start(), Direction::Reverse, narrow).unwrap();
    assert_eq!(walk["open"].as_array().unwrap().len(), 1);
    assert_eq!(walk["openOmitted"], 1);
}
