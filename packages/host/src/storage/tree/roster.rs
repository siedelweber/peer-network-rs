use super::tests::{budget, forks, snapshot};
use super::{DeclarationUse, Error, Generation, Identity, MemoryTree, Retained, StorageError, Usage, Write};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct IndexRows {
    pub placements: BTreeMap<(super::EpochScope, Identity, u64), Identity>,
    pub children: BTreeSet<(super::EpochScope, Option<Identity>, Identity)>,
}

type Debit = (pn_records::ActId, Identity, Vec<u8>);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct DescriptorView {
    first: Identity,
    start: u64,
    parent_segment: Option<Identity>,
    fork: Option<Identity>,
    cutoff: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Placement {
    segment: Identity,
    descriptor: Option<DescriptorView>,
    first_child: Option<Identity>,
}

// This test-only contract exposes complete snapshots and interruption boundaries,
// not a production reader. Logical outcomes at sufficient budgets are shared;
// interruption points, charge plans and damage hooks belong to each representation.
pub(super) trait Contract<'a>: Default {
    fn install(&mut self, input: &'a Generation) -> Result<bool, Error>;
    fn write(&mut self, input: &'a Retained) -> Result<bool, Error>;
    fn staged(&mut self, input: &'a Retained, stop: Option<usize>) -> (Result<bool, Error>, Vec<Write>);
    fn snapshot(&self) -> String;
    fn immutable_rows(&self) -> BTreeMap<String, String>;
    fn origins(&self, input: &Retained) -> Result<Vec<Debit>, Error>;
    fn selections(&self, input: &Retained) -> Vec<(DeclarationUse, Identity)>;
    fn placement(&self, input: &Retained) -> Placement;
    fn index_rows(&self) -> IndexRows;
    fn damage(&mut self, input: &'a Retained, parent: &'a Retained, damage: Damage);
}
impl<'a> Contract<'a> for MemoryTree<'a> {
    fn index_rows(&self) -> IndexRows {
        IndexRows {
            placements: self
                .placements
                .iter()
                .map(|((s, g, d), v)| (((*s).clone(), *g, *d), *v))
                .collect(),
            children: self
                .direct_children
                .iter()
                .map(|((s, p, i), ())| ((*s).clone(), *p, *i))
                .collect(),
        }
    }
    fn placement(&self, input: &Retained) -> Placement {
        let key = (input.event().0, *input.event().1);
        Placement {
            segment: self.results[&key].segment,
            descriptor: self.segments.get(&key).map(|d| DescriptorView {
                first: d.first,
                start: d.start,
                parent_segment: d.parent_segment,
                fork: d.fork,
                cutoff: d.cutoff,
            }),
            first_child: self.children.get(&key).copied(),
        }
    }
    fn damage(&mut self, input: &'a Retained, parent: &'a Retained, damage: Damage) {
        match damage {
            Damage::MissingLaw
            | Damage::WrongFirstLabel
            | Damage::InvalidMinimum
            | Damage::IneffectiveSelection
            | Damage::SecondLaw
            | Damage::SecondLawBefore => self.damage_law(input, damage),
            Damage::MissingDescriptor | Damage::WrongDescriptor | Damage::WrongCutoff | Damage::WrongForkParent => {
                self.damage_descriptor(input, parent, damage);
            }
            Damage::DuplicateAncestorAct
            | Damage::MissingMembership
            | Damage::MissingPlacement
            | Damage::ForeignPlacement
            | Damage::MissingChild
            | Damage::Observation => self.damage_index(input, parent, damage),
            Damage::ResultBytes
            | Damage::ResultChunks
            | Damage::ResultReferences
            | Damage::ResultDebits
            | Damage::DebitLength
            | Damage::DebitChunks
            | Damage::EmptyChunk
            | Damage::ReferenceOrder
            | Damage::DuplicateMembership
            | Damage::RepeatedAncestorAct
            | Damage::ReoriginatedIntroduction
            | Damage::CrossSiblingOrigin
            | Damage::UnsupportedLaw
            | Damage::ParentDepth
            | Damage::InheritedUse
            | Damage::RetryUse
            | Damage::DebitBytes
            | Damage::DebitAct => self.damage_result(parent, damage),
        }
    }
    fn install(&mut self, input: &'a Generation) -> Result<bool, Error> {
        self.install_generation(input, budget(), &mut Usage::default())
    }
    fn write(&mut self, input: &'a Retained) -> Result<bool, Error> {
        self.commit(input, Some("unstable"), budget(), &mut Usage::default())
            .map(|j| j.inserted)
    }
    fn staged(&mut self, input: &'a Retained, stop: Option<usize>) -> (Result<bool, Error>, Vec<Write>) {
        let mut events = Vec::new();
        let result = self
            .commit_inner(
                input,
                Some("unstable"),
                &mut super::Meter {
                    limit: budget(),
                    used: Usage::default(),
                },
                &mut |event| {
                    let refuse = stop == Some(events.len());
                    events.push(event);
                    if refuse { Err(StorageError::Injected.into()) } else { Ok(()) }
                },
            )
            .map(|j| j.inserted);
        (result, events)
    }
    fn snapshot(&self) -> String {
        snapshot(self)
    }
    fn immutable_rows(&self) -> BTreeMap<String, String> {
        let mut rows = BTreeMap::new();
        for (key, value) in self.results.iter() {
            rows.insert(format!("result:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.scopes.iter() {
            rows.insert(format!("scope:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.segments.iter() {
            rows.insert(format!("segment:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.observations.iter() {
            rows.insert(format!("observation:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.introductions.iter() {
            rows.insert(format!("origin:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.children.iter() {
            rows.insert(format!("child:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.placements.iter() {
            rows.insert(format!("placement:{key:?}"), format!("{value:?}"));
        }
        for (key, value) in self.direct_children.iter() {
            rows.insert(format!("direct-child:{key:?}"), format!("{value:?}"));
        }
        for generation in &self.generations {
            rows.insert(
                format!("generation:{:?}", generation.declaration.scope),
                format!("{generation:?}"),
            );
        }
        rows
    }
    fn origins(&self, input: &Retained) -> Result<Vec<Debit>, Error> {
        let row = self
            .results
            .get(&(input.event().0, *input.event().1))
            .ok_or(StorageError::CorruptHistory)?;
        Ok(self
            .ancestor_debits(
                row,
                &mut super::Meter {
                    limit: budget(),
                    used: Usage::default(),
                },
            )?
            .into_iter()
            .map(|d| (d.vintage.key.act.clone(), d.origin, d.vintage.bytes.clone()))
            .collect())
    }
    fn selections(&self, input: &Retained) -> Vec<(DeclarationUse, Identity)> {
        self.results[&(input.event().0, *input.event().1)]
            .references
            .iter()
            .map(|r| (r.use_.clone(), r.origin))
            .collect()
    }
}

// Damage families of the test-only contract, one helper each; the contract's damage dispatches by family.
impl<'a> MemoryTree<'a> {
    fn damage_law(&mut self, input: &'a Retained, damage: Damage) {
        match damage {
            Damage::MissingLaw => self.generations.clear(),
            Damage::WrongFirstLabel | Damage::InvalidMinimum | Damage::IneffectiveSelection => {
                let mut generation = self.generations[0].declaration.clone();
                match damage {
                    Damage::WrongFirstLabel => generation.label = "successor".into(),
                    Damage::InvalidMinimum => generation.minimum = 2,
                    Damage::IneffectiveSelection => {
                        let selected = input
                            .declarations()
                            .iter()
                            .find(|u| super::unqualified(u.version.family))
                            .unwrap();
                        generation.closures.push(super::Closure {
                            family: selected.version.family,
                            key: selected.version.key.clone(),
                            edition: selected.version.edition.clone(),
                            closes_at: selected.selected_at,
                        });
                        self.generations[0].closures.push(generation.closures.len() - 1);
                    }
                    _ => unreachable!("law damage selected above"),
                }
                self.generations[0].declaration = Box::leak(Box::new(generation));
            }
            Damage::SecondLaw | Damage::SecondLawBefore => {
                let mut second = self.generations[0].declaration.clone();
                second.ordinal = 2;
                let installed = super::Installed {
                    declaration: Box::leak(Box::new(second)),
                    versions: Vec::new(),
                    closures: Vec::new(),
                };
                if matches!(damage, Damage::SecondLawBefore) {
                    self.generations.insert(0, installed);
                } else {
                    self.generations.push(installed);
                }
            }
            _ => unreachable!("law damage selected by the caller"),
        }
    }
    fn damage_descriptor(&mut self, input: &'a Retained, parent: &'a Retained, damage: Damage) {
        let (scope, identity, _, _) = input.event();
        let segment = self.results[&(scope, *identity)].segment;
        if matches!(damage, Damage::MissingDescriptor) {
            self.segments.erase(&(scope, segment));
        } else {
            let descriptor = self.segments.get_mut(&(scope, segment)).unwrap();
            match damage {
                Damage::WrongDescriptor => descriptor.first = *parent.event().1,
                Damage::WrongCutoff => descriptor.cutoff += 1,
                Damage::WrongForkParent => descriptor.fork = Some(*forks().other_root[0].event().1),
                _ => unreachable!("descriptor damage selected by the caller"),
            }
        }
    }
    fn damage_index(&mut self, input: &'a Retained, parent: &'a Retained, damage: Damage) {
        let (scope, identity, ancestor, depth) = input.event();
        match damage {
            Damage::DuplicateAncestorAct => {
                let duplicate = self.results[&(scope, *parent.event().1)].introductions[0].clone();
                let segment = self.results[&(scope, *identity)].segment;
                self.results
                    .get_mut(&(scope, *identity))
                    .unwrap()
                    .introductions
                    .push(duplicate);
                let slot = super::Index::prepare(
                    (scope, segment, depth),
                    &mut super::Meter {
                        limit: budget(),
                        used: Usage::default(),
                    },
                )
                .unwrap();
                self.introductions.publish(slot, *identity);
            }
            Damage::MissingMembership => {
                let segment = self.results[&(scope, *identity)].segment;
                self.introductions.erase(&(scope, segment, depth));
            }
            Damage::MissingPlacement | Damage::ForeignPlacement | Damage::MissingChild => {
                let segment = self.results[&(scope, *identity)].segment;
                match damage {
                    Damage::MissingPlacement => self.placements.erase(&(scope, segment, depth)),
                    Damage::ForeignPlacement => *self.placements.get_mut(&(scope, segment, depth)).unwrap() = *parent.event().1,
                    Damage::MissingChild => self.direct_children.erase(&(scope, ancestor.copied(), *identity)),
                    _ => unreachable!("index damage only"),
                }
            }
            Damage::Observation => {
                let version = &input
                    .declarations()
                    .iter()
                    .find(|u| !super::unqualified(u.version.family))
                    .unwrap()
                    .version;
                let slot = super::Index::prepare(
                    (version.family, version.key.as_str(), version.edition.as_str()),
                    &mut super::Meter {
                        limit: budget(),
                        used: Usage::default(),
                    },
                )
                .unwrap();
                self.observations.publish(slot, version);
            }
            _ => unreachable!("index damage selected by the caller"),
        }
    }
    fn damage_result(&mut self, parent: &'a Retained, damage: Damage) {
        let row = self.results.get_mut(&(parent.event().0, *parent.event().1)).unwrap();
        match damage {
            Damage::ResultBytes => {
                let part = row.chunks.first_mut().unwrap();
                *part = &part[..part.len() - 1];
            }
            Damage::ResultChunks => row.chunks.push(row.chunks[0]),
            Damage::ResultReferences => {
                row.references.push(row.references[0]);
            }
            Damage::ResultDebits => row.introductions.clear(),
            Damage::DebitLength => {
                let part = row.introductions.first_mut().unwrap().chunks.first_mut().unwrap();
                *part = &part[..part.len() - 1];
            }
            Damage::DebitChunks => {
                let introduction = row.introductions.first_mut().unwrap();
                introduction.chunks.push(introduction.chunks[0]);
            }
            Damage::EmptyChunk => row.chunks.insert(0, &[]),
            Damage::ReferenceOrder => row.references.swap(0, 1),
            Damage::DuplicateMembership => row.introductions.push(row.introductions[0].clone()),
            Damage::RepeatedAncestorAct => row.introductions[1] = row.introductions[0].clone(),
            Damage::ReoriginatedIntroduction => row.introductions[0].origin = *forks().main[0].event().1,
            Damage::CrossSiblingOrigin => {
                row.references
                    .iter_mut()
                    .find(|r| super::unqualified(r.use_.version.family))
                    .unwrap()
                    .origin = *forks().side[2].event().1;
            }
            Damage::UnsupportedLaw => row.label = "successor",
            Damage::ParentDepth => row.input = &forks().main[0],
            Damage::InheritedUse | Damage::RetryUse => {
                let selected = row
                    .references
                    .iter_mut()
                    .find(|r| super::unqualified(r.use_.version.family))
                    .unwrap();
                let mut changed = selected.use_.clone();
                changed.version.edition.push_str("-damaged");
                selected.use_ = Box::leak(Box::new(changed));
            }
            Damage::DebitBytes => {
                let introduction = row.introductions.first_mut().unwrap();
                let mut bytes = introduction.vintage.bytes.clone();
                *bytes.last_mut().unwrap() ^= 1;
                introduction.chunks = vec![Box::leak(bytes.into_boxed_slice())];
            }
            Damage::DebitAct => {
                let introduction = row.introductions.first_mut().unwrap();
                let mut vintage = introduction.vintage.clone();
                vintage.key.act.sequence += 50;
                introduction.vintage = Box::leak(Box::new(vintage));
            }
            _ => unreachable!("result damage selected by the caller"),
        }
    }
}

pub(super) fn fork_conformance<A: Contract<'static>>() {
    let fixture = forks();
    let [root, ancestor, left, descendant] = fixture.main.as_slice() else {
        panic!("four declared inputs")
    };
    let right = &fixture.side[2];
    let mut store = A::default();
    assert_eq!(store.install(&fixture.generation), Ok(true));
    let mut expected_indexes = IndexRows::default();
    for input in [root, ancestor, right, left, descendant, &fixture.other_root[0]] {
        let before = store.immutable_rows();
        assert_eq!(store.write(input), Ok(true), "a new sibling or root is accepted");
        let (scope, identity, parent, depth) = input.event();
        expected_indexes
            .placements
            .insert((scope.clone(), store.placement(input).segment, depth), *identity);
        expected_indexes.children.insert((scope.clone(), parent.copied(), *identity));
        assert_eq!(
            store.index_rows(),
            expected_indexes,
            "every result has exactly its placement and direct-child entry"
        );
        let after = store.immutable_rows();
        for (key, row) in before {
            assert_eq!(
                after.get(&key),
                Some(&row),
                "a fork neither rewrites nor rekeys any retained row"
            );
        }
    }
    fork_placement(&store);
    let expected = left.debits().iter().find(|v| v.key.act.sequence == 3).unwrap();
    let domain = store.origins(descendant).unwrap();
    assert_eq!(
        domain
            .iter()
            .find(|(act, _, _)| act == &expected.key.act)
            .map(|(_, origin, bytes)| (*origin, bytes.as_slice())),
        Some((*left.event().1, expected.bytes.as_slice())),
        "the introduction stays at B above B"
    );
    assert!(
        !store
            .origins(right)
            .unwrap()
            .iter()
            .any(|(act, _, _)| act == &expected.key.act),
        "a sibling's debit is absent"
    );
    for (selection, origin) in store.selections(descendant) {
        if super::unqualified(selection.version.family)
            && root
                .declarations()
                .iter()
                .any(|u| super::coordinate(u) == super::coordinate(&selection))
        {
            assert_eq!(origin, *root.event().1, "a descendant keeps the original judgement use");
        }
    }
    let before = store.snapshot();
    assert_eq!(store.write(right), Ok(false), "side retry is unchanged");
    assert_eq!(store.snapshot(), before);
    assert_eq!(
        store.write(&fixture.side_debit[2]),
        Err(Error::Storage(StorageError::EpochConflict)),
        "same position with different content conflicts"
    );
    assert_eq!(store.snapshot(), before);
    assert_eq!(store.write(&fixture.other_context[0]), Err(Error::ContextConflict));
    assert_eq!(store.snapshot(), before);
    let mut independent = A::default();
    assert_eq!(independent.install(&fixture.generation), Ok(true));
    for input in [root, ancestor, left, &fixture.side_debit[2]] {
        assert_eq!(independent.write(input), Ok(true));
    }
    for (input, origin) in [(left, *left.event().1), (&fixture.side_debit[2], *right.event().1)] {
        assert_eq!(
            independent
                .origins(input)
                .unwrap()
                .iter()
                .find(|(act, _, _)| act == &expected.key.act)
                .map(|(_, id, _)| *id),
            Some(origin),
            "the same act has independent origins on siblings"
        );
    }
}

fn fork_placement<A: Contract<'static>>(store: &A) {
    let fixture = forks();
    let [root, ancestor, left, descendant] = fixture.main.as_slice() else {
        panic!("four declared inputs")
    };
    let right = &fixture.side[2];
    assert_eq!(
        store.placement(ancestor).first_child,
        Some(*right.event().1),
        "the first child remains C"
    );
    assert_eq!(
        store.placement(right),
        Placement {
            segment: *root.event().1,
            descriptor: None,
            first_child: None,
        },
        "the first child continues without a descriptor"
    );
    assert_eq!(
        store.placement(left),
        Placement {
            segment: *left.event().1,
            descriptor: Some(DescriptorView {
                first: *left.event().1,
                start: 3,
                parent_segment: Some(*root.event().1),
                fork: Some(*ancestor.event().1),
                cutoff: 2
            }),
            first_child: Some(*descendant.event().1),
        },
        "the later child opens exactly its own fork descriptor"
    );
}

pub(super) fn interruption_conformance<A: Contract<'static>>() {
    let fixture = forks();
    let [root, ancestor, left, _] = fixture.main.as_slice() else {
        panic!("four declared inputs")
    };
    for input in [&fixture.other_root[0], &fixture.side_debit[2], ancestor] {
        let setup = || {
            let mut store = A::default();
            assert_eq!(store.install(&fixture.generation), Ok(true));
            for prior in [root, ancestor, left] {
                if input.event().1 == ancestor.event().1 && prior.event().1 != root.event().1 {
                    break;
                }
                assert_eq!(store.write(prior), Ok(true));
            }
            store
        };
        let mut store = setup();
        let (result, events) = store.staged(input, None);
        assert_eq!(result, Ok(true));
        assert_eq!(events.last(), Some(&Write::Publish));
        super::tests::index_events(&events);
        for stop in 0..events.len() {
            let mut store = setup();
            let before = store.snapshot();
            assert_eq!(store.staged(input, Some(stop)).0, Err(Error::Storage(StorageError::Injected)));
            assert_eq!(
                store.snapshot(),
                before,
                "every interrupted staged mutation rolls back the whole candidate"
            );
            assert_eq!(store.write(input), Ok(true));
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Damage {
    MissingPlacement,
    ForeignPlacement,
    MissingChild,
    ResultBytes,
    ResultChunks,
    ResultReferences,
    ResultDebits,
    DebitLength,
    DebitChunks,
    EmptyChunk,
    MissingMembership,
    ReferenceOrder,
    DuplicateMembership,
    MissingDescriptor,
    WrongDescriptor,
    WrongCutoff,
    WrongForkParent,
    CrossSiblingOrigin,
    DuplicateAncestorAct,
    RepeatedAncestorAct,
    ReoriginatedIntroduction,
    IneffectiveSelection,
    MissingLaw,
    UnsupportedLaw,
    SecondLaw,
    SecondLawBefore,
    WrongFirstLabel,
    InvalidMinimum,
    ParentDepth,
    InheritedUse,
    Observation,
    DebitBytes,
    DebitAct,
    RetryUse,
}

fn damaged<A: Contract<'static>>(damage: Damage, retry: bool, expected: Error) {
    let fixture = forks();
    let [root, ancestor, parent, child] = fixture.main.as_slice() else {
        panic!("four declared inputs")
    };
    let mut store = A::default();
    assert_eq!(store.install(&fixture.generation), Ok(true));
    for input in [root, ancestor] {
        assert_eq!(store.write(input), Ok(true));
    }
    let (input, damaged_parent) = if matches!(damage, Damage::ParentDepth) {
        (parent, ancestor)
    } else {
        assert_eq!(store.write(parent), Ok(true));
        (if retry { parent } else { child }, parent)
    };
    store.damage(input, damaged_parent, damage);
    let before = store.snapshot();
    assert_eq!(
        store.write(input),
        Err(expected),
        "private refusal: {damage:?}, retry={retry}"
    );
    assert_eq!(store.snapshot(), before, "private refusal changes no retained row");
}

pub(super) fn refusal_conformance<A: Contract<'static>>() {
    // These are stored-state damage controls, not contradictory public packages.
    for (damage, expected) in [
        (Damage::Observation, Error::Storage(StorageError::CorruptHistory)),
        (Damage::DebitAct, Error::Storage(StorageError::DebitConflict)),
        (Damage::InheritedUse, Error::Storage(StorageError::SelectedContentMismatch)),
        (Damage::ParentDepth, Error::Storage(StorageError::CorruptHistory)),
        (Damage::DebitBytes, Error::Storage(StorageError::DebitConflict)),
    ] {
        damaged::<A>(damage, false, expected);
    }
    for damage in [Damage::DebitAct, Damage::RetryUse, Damage::DebitBytes] {
        damaged::<A>(damage, true, Error::Storage(StorageError::CorruptHistory));
    }
    let fixture = forks();
    let mut store = A::default();
    assert_eq!(store.install(&fixture.generation), Ok(true));
    for input in &fixture.main[..3] {
        assert_eq!(store.write(input), Ok(true));
    }
    let before = store.snapshot();
    assert_eq!(
        store.write(&fixture.other_binding[3]),
        Err(Error::PredecessorMismatch),
        "admitted alternate parent content cannot replace the retained binding"
    );
    assert_eq!(store.snapshot(), before);
}

// Owned inspection is test work outside the reconstruction allowance. Adapters compare
// public read evidence here without prescribing the production carrier of another store.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ReadView {
    pub(super) identity: Identity,
    pub(super) parent: Option<Identity>,
    pub(super) depth: u64,
    pub(super) label: String,
    pub(super) generation: u64,
    pub(super) bytes: Vec<u8>,
    pub(super) selections: Vec<(DeclarationUse, Identity)>,
    pub(super) debits: Vec<(crate::admitted_result::DebitKey, u64, Identity, Vec<u8>)>,
}

pub(super) trait ReadContract {
    fn snapshot(&self) -> String;
    fn read(&self, scope: &super::EpochScope, identity: Identity, depth: Option<u64>) -> Result<Option<ReadView>, Error>;
}
impl ReadContract for MemoryTree<'static> {
    fn snapshot(&self) -> String {
        Contract::snapshot(self)
    }
    fn read(&self, scope: &super::EpochScope, identity: Identity, depth: Option<u64>) -> Result<Option<ReadView>, Error> {
        let mut reader = self.reader(super::ReadBudget {
            rows: 100_000,
            bytes: Some(100_000_000),
        });
        let result = match depth {
            Some(depth) => reader.as_of(scope, identity, depth),
            None => reader.exact(scope, identity),
        };
        result.map(|result| {
            result.map(|r| ReadView {
                identity: r.identity,
                parent: r.parent,
                depth: r.depth,
                label: r.label.into(),
                generation: r.generation,
                bytes: r.bytes,
                selections: r.selections.into_iter().map(|s| (s.use_.clone(), s.origin)).collect(),
                debits: r
                    .debits
                    .into_iter()
                    .map(|d| (d.vintage.key.clone(), d.vintage.disclosure.boundary, d.origin, d.bytes))
                    .collect(),
            })
        })
    }
}

pub(super) fn read_conformance<A: ReadContract + Contract<'static>>() {
    for main_first in [true, false] {
        read_arrangement::<A>(main_first);
    }
}

fn read_arrangement<A: ReadContract + Contract<'static>>(main_first: bool) {
    let f = forks();
    let mut store = A::default();
    assert_eq!(store.install(&f.generation), Ok(true));
    let siblings = if main_first {
        [&f.main[2], &f.side[2]]
    } else {
        [&f.side[2], &f.main[2]]
    };
    for input in [&f.main[0], &f.main[1], siblings[0], siblings[1], &f.main[3], &f.other_root[0]] {
        assert_eq!(store.write(input), Ok(true));
    }
    read_assertions(&store);
}

pub(super) fn read_assertions<A: ReadContract>(store: &A) {
    let f = forks();
    let before = store.snapshot();
    for tip in [&f.side[2], &f.main[3]] {
        for depth in [4, 0, 2, 5, 1, 3] {
            let got = store.read(tip.event().0, *tip.event().1, Some(depth));
            assert!(
                got.is_ok(),
                "valid branch read preserves its named path and recorded selections: {got:?}"
            );
            let got = got.unwrap();
            let expected = match depth {
                0 => None,
                1 => Some(&f.main[0]),
                2 => Some(&f.main[1]),
                _ if tip.event().1 == f.side[2].event().1 => Some(&f.side[2]),
                3 => Some(&f.main[2]),
                _ => Some(&f.main[3]),
            };
            assert_eq!(
                got.as_ref().map(|r| r.identity),
                expected.map(|r| *r.event().1),
                "as-of stays on the named branch"
            );
            if let (Some(got), Some(expected)) = (got, expected) {
                assert_eq!(got.parent, expected.event().2.copied());
                assert_eq!(got.depth, expected.event().3);
                assert_eq!((got.label.as_str(), got.generation), ("unstable", 1));
                assert_eq!(got.bytes, expected.bytes(), "retained bytes are unchanged");
                assert_eq!(
                    got.selections.iter().map(|s| &s.0).collect::<Vec<_>>(),
                    expected.declarations().iter().collect::<Vec<_>>()
                );
                assert_eq!(got.debits.len(), expected.debits().len(), "no sibling debit enters the read");
                let path = if tip.event().1 == f.side[2].event().1 {
                    &f.side
                } else {
                    &f.main
                };
                let path = &path[..usize::try_from(expected.event().3).unwrap()];
                for (use_, origin) in &got.selections {
                    let first = path.iter().find(|r| r.declarations().contains(use_)).unwrap();
                    assert_eq!(*origin, *first.event().1, "selection origin is its first ancestor use");
                }
                assert!(
                    got.debits.windows(2).all(|pair| pair[0].0.act < pair[1].0.act),
                    "debits are in act order"
                );
                for (key, writing_boundary, origin, bytes) in got.debits {
                    let first = path.iter().find(|r| r.debits().iter().any(|v| v.key.act == key.act)).unwrap();
                    assert_eq!(origin, *first.event().1, "debit origin is its ancestor introduction");
                    let vintage = expected.debits().iter().find(|v| v.key == key).unwrap();
                    assert_eq!(writing_boundary, vintage.disclosure.boundary);
                    assert_eq!(&bytes, &vintage.bytes, "complete vintage bytes are unchanged");
                }
            }
            assert_eq!(store.snapshot(), before, "reads preserve the complete state");
        }
    }
    assert_eq!(store.read(f.main[0].event().0, [255; 32], None), Ok(None));
    assert_eq!(store.read(f.main[0].event().0, [255; 32], Some(1)), Err(Error::MissingTip));
    assert_eq!(store.snapshot(), before);
}
