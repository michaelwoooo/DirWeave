//! Windows task management. No elevation, persistent service, or process-wide ETW session.
#![cfg(windows)]

mod scan;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::collector::{HardwareSource, SystemSource, WinSystemSource};
use argus_core::hardware::{Hardware, HardwareTracker};
use argus_core::{
    Collector, MetaStore, SystemStats, actions, connections, details, services, startup,
};
pub use argus_core::{
    ProcessBirthMs, ProcessRow, Snapshot,
    actions::ActionError,
    connections::Connection,
    details::ProcessDetails,
    inspector::{Entry, Kind},
    services::{ServiceAction, ServiceInfo},
    signatures::Signature,
    startup::StartupItem,
};
pub use scan::{inspect, lockers, scan_helper};

/// One system-wide reading, without per-process data.
#[derive(Debug, Default, Clone, Copy)]
pub struct Metrics {
    /// Utilization of all logical processors, in percent.
    pub cpu: f64,
    /// Percent of physical memory in use.
    pub memory: f64,
    /// Combined disk reads in bytes per second.
    pub read: f64,
    /// Combined disk writes in bytes per second.
    pub write: f64,
    /// Non-virtual adapters, received bytes per second.
    pub download: f64,
    /// Non-virtual adapters, sent bytes per second.
    pub upload: f64,
    /// Busiest GPU engine in percent, if reported.
    pub gpu: Option<f64>,
}

impl Metrics {
    fn from_stats(system: &SystemStats, hardware: &Hardware) -> Self {
        let mut metrics = Self {
            cpu: f64::from(system.cpu),
            memory: 100. * system.mem_used as f64 / system.mem_total.max(1) as f64,
            gpu: hardware
                .gpus
                .iter()
                .map(|g| f64::from(g.util))
                .reduce(f64::max),
            ..Self::default()
        };
        for disk in &hardware.disks {
            metrics.read += disk.read.unwrap_or_default() as f64;
            metrics.write += disk.write.unwrap_or_default() as f64;
        }
        for nic in &hardware.nics {
            if nic.info.kind != "virtual" {
                metrics.download += nic.rx as f64;
                metrics.upload += nic.tx as f64;
            }
        }
        metrics
    }
}

impl From<&Snapshot> for Metrics {
    fn from(s: &Snapshot) -> Self {
        Self::from_stats(&s.system, &s.hardware)
    }
}

/// Only system counters; never starts the process tracker or signature workers.
pub struct SystemSampler(WinSystemSource, HardwareTracker);
impl Default for SystemSampler {
    fn default() -> Self {
        Self::new()
    }
}
impl SystemSampler {
    /// Initialize counter baselines on the status worker.
    pub fn new() -> Self {
        Self(WinSystemSource::new(), HardwareTracker::new())
    }
    /// Sample relative to the previous call on this worker.
    pub fn sample(&mut self) -> Metrics {
        Metrics::from_stats(&self.0.sample(), &self.1.sample(&[]))
    }
}

/// A window-scoped monitor. Construct and poll it on the same background thread.
pub struct Monitor {
    collector: Collector,
    meta: Arc<MetaStore>,
    services: services::ServiceCatalog,
}

impl Default for Monitor {
    fn default() -> Self {
        let meta = MetaStore::new();
        Self {
            collector: Collector::for_task_manager(Arc::clone(&meta)),
            meta,
            services: services::ServiceCatalog::default(),
        }
    }
}

impl Monitor {
    /// Collect system and process counters for the same interval.
    pub fn sample(&mut self) -> Snapshot {
        self.collector.sample()
    }
    /// Refresh service states without repeatedly loading unchanged service configurations.
    pub fn services(&self) -> Result<Vec<ServiceInfo>, ActionError> {
        self.services.list()
    }
    /// Enumerate startup entries accessible to the current account.
    pub fn startup(&self) -> Vec<StartupItem> {
        startup::list(&self.meta)
    }
    /// Enumerate current TCP and UDP endpoints, including listeners.
    pub fn connections(&self) -> Vec<Connection> {
        connections::list()
    }
}

/// PID paired with its creation timestamp, never a bare PID for an action.
#[derive(Clone, Copy, Debug, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub struct Id(pub u32, pub ProcessBirthMs);

impl From<&ProcessRow> for Id {
    fn from(p: &ProcessRow) -> Self {
        Self(p.pid, p.create_time)
    }
}

impl Id {
    /// Exclude system slots and unverifiable timestamps.
    pub fn valid(self) -> bool {
        self.0 > 4 && self.1.raw() > 0
    }
    /// Query the original instance rather than whichever process now has this PID.
    pub fn details(self, path: Option<&str>) -> ProcessDetails {
        details::query_instance(self.0, self.1, path)
    }
}

/// Verify the on-disk image on demand, never on the UI thread.
pub fn signature(path: &str) -> Arc<Signature> {
    argus_core::SignatureStore::new(None).check(path)
}

/// Indexes in the caller's sort order. A PID alone is not evidence of parentage.
pub fn hierarchy(rows: &[ProcessRow], order: &[usize]) -> Vec<(usize, usize)> {
    let by_pid: HashMap<_, _> = order.iter().map(|&i| (rows[i].pid, i)).collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for &i in order {
        let p = &rows[i];
        if let Some(&parent) = by_pid.get(&p.ppid)
            && parent != i
            && p.ppid != 0
            && rows[parent].create_time.raw() > 0
            && rows[parent].create_time <= p.create_time
        {
            children.entry(parent).or_default().push(i);
        } else {
            roots.push(i);
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(order.len());
    for &root in roots.iter().chain(order) {
        if seen.contains(&root) {
            continue;
        }
        let mut stack = vec![(root, 0)];
        while let Some((i, depth)) = stack.pop() {
            if seen.insert(i) {
                out.push((i, depth));
                if let Some(group) = children.get(&i) {
                    stack.extend(group.iter().rev().map(|&child| (child, depth + 1)));
                }
            }
        }
    }
    out
}

/// An explicit user action awaiting confirmation.
#[derive(Clone, Debug)]
pub enum Change {
    /// End only the confirmed process instances.
    End(EndPlan),
    /// Control a service by its internal name, not its localized label.
    Service(String, ServiceAction),
    /// Set an entry by provider ID to the requested enabled state.
    Startup(String, bool),
}

/// Freeze the exact instances shown at confirmation time, not a live PID subtree.
#[derive(Clone, Debug)]
pub struct EndPlan(Vec<Id>);
impl EndPlan {
    /// Reject the whole plan if any target is protected or stale.
    pub fn prepare(rows: &[ProcessRow], root: Id, tree: bool) -> Option<Self> {
        let order: Vec<_> = (0..rows.len()).collect();
        let sorted = hierarchy(rows, &order);
        let at = sorted
            .iter()
            .position(|&(i, _)| Id::from(&rows[i]) == root)?;
        let depth = sorted[at].1;
        let mut targets = Vec::new();
        for &(i, d) in &sorted[at..] {
            if !targets.is_empty() && (!tree || d <= depth) {
                break;
            }
            let p = &rows[i];
            let id = Id::from(p);
            if !id.valid()
                || id.0 == std::process::id()
                || p.windows_core
                || p.stale
                || p.counters_pending
            {
                return None;
            }
            targets.push(id);
        }
        targets.reverse();
        Some(Self(targets))
    }
    /// Number of process instances covered by the confirmation.
    pub fn count(&self) -> usize {
        self.0.len()
    }
}

/// Partial results matter: a child may already have exited when a tree is ended.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Successful requests.
    pub changed: usize,
    /// Failed requests.
    pub failed: usize,
    /// First failure for display alongside the counts.
    pub error: Option<ActionError>,
}
impl Change {
    /// Apply a confirmed operation with the current user rights.
    pub fn execute(self) -> Outcome {
        let mut result = Outcome::default();
        let mut record = |r| match r {
            Ok(()) => result.changed += 1,
            Err(e) => {
                result.failed += 1;
                result.error.get_or_insert(e);
            }
        };
        match self {
            Self::End(plan) => {
                for Id(pid, birth) in plan.0 {
                    record(actions::terminate(pid, birth, false));
                }
            }
            Self::Service(name, op) => {
                record(services::ServiceCatalog::default().control(&name, op));
            }
            Self::Startup(id, enabled) => record(startup::set_enabled(&id, enabled)),
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(pid: u32, parent: u32, time: i64) -> ProcessRow {
        ProcessRow {
            pid,
            ppid: parent,
            create_time: ProcessBirthMs(time),
            ..Default::default()
        }
    }
    #[test]
    fn pid_reuse_and_disappearing_parents_are_not_descendants() {
        let rows = [
            row(51, 0, 8),
            row(52, 51, 9),
            row(53, 51, 5),
            row(54, 55, 12),
            row(55, 52, 11),
        ];
        assert_eq!(
            hierarchy(&rows, &[0, 1, 2, 3, 4]),
            [(0, 0), (1, 1), (4, 2), (3, 3), (2, 0)]
        );
        let ids = |tree| {
            EndPlan::prepare(&rows, Id::from(&rows[0]), tree)
                .unwrap()
                .0
                .into_iter()
                .map(|i| i.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(true), [54, 55, 52, 51]);
        assert_eq!(ids(false), [51]);
        assert!(EndPlan::prepare(&rows, Id(51, ProcessBirthMs(6)), false).is_none());
    }
    #[test]
    fn protected_unknown_and_self_are_never_targets() {
        let mut rows = [
            row(51, 0, 8),
            row(std::process::id(), 51, 9),
            row(53, 0, 0),
            row(4, 0, 1),
        ];
        for p in &rows {
            assert!(EndPlan::prepare(&rows, Id::from(p), true).is_none());
        }
        rows[0].windows_core = true;
        assert!(EndPlan::prepare(&rows, Id::from(&rows[0]), false).is_none());
    }
    #[test]
    fn only_the_disposable_child_with_matching_birth_can_be_ended() {
        use std::process::{Command, Stdio};
        let exe = std::env::current_exe().unwrap();
        let mut child = Command::new(&exe)
            .args(["--exact", "tests::wait_for_parent", "--ignored"])
            .env("DIRWEAVE_TEST_STDIN", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let found = argus_core::process::find(exe.file_name().unwrap().to_str().unwrap())
            .into_iter()
            .find(|p| p.pid == child.id())
            .unwrap();
        assert_eq!(found.parent_pid, std::process::id());
        let mut target = row(child.id(), found.parent_pid, found.create_time.raw() - 1);
        let request = |p: &ProcessRow| {
            let plan = EndPlan::prepare(std::slice::from_ref(p), Id::from(p), false).unwrap();
            Change::End(plan).execute()
        };
        assert_eq!(request(&target).error, Some(ActionError::NotFound));
        assert!(child.try_wait().unwrap().is_none());
        target.create_time = found.create_time;
        let result = request(&target);
        assert_eq!(result.changed, 1, "{result:?}");
        child.wait().unwrap();
    }
    #[test]
    #[ignore = "subprocess fixture, launched by the identity test"]
    fn wait_for_parent() {
        if std::env::var_os("DIRWEAVE_TEST_STDIN").is_some() {
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }
    #[test]
    fn cycles_do_not_repeat_rows() {
        let rows = [row(53, 52, 8), row(52, 53, 8)];
        assert_eq!(hierarchy(&rows, &[1, 0]), [(1, 0), (0, 1)]);
    }
}
