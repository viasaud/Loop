//! What the Mac is made of: its model, chip, cores, graphics, memory and battery, as macOS
//! describes them without asking for a password. None of it changes while the Mac runs, except
//! the battery's capacity, so it is read when the Specs page opens.

use crate::cf::{DictExt, Dict, Value};
use crate::sys::{ioreg, sysctl};

/// One kind of CPU core: its name ("Performance", "Efficiency"), how many, and the L2 cache
/// each cluster of them shares.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CoreKindSpec {
    pub name: String,
    pub count: i64,
    pub l2_cache: Option<u64>,
    /// How many of these cores share each L2 cache (hw.perflevelN.cpusperl2): the size of a cluster.
    pub cores_per_l2: Option<i64>,
    /// The fastest these cores run, in megahertz.
    pub max_mhz: Option<f64>,
}

impl CoreKindSpec {
    /// How many clusters these cores make, when the cluster size is known.
    pub fn clusters(&self) -> Option<i64> {
        self.cores_per_l2.filter(|&n| n > 0).map(|n| (self.count + n - 1) / n)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MacSpecs {
    /// "MacBook Pro (14-inch, M5 Pro)", from the device tree.
    pub model_name: Option<String>,
    /// "Mac17,9" (hw.model).
    pub identifier: Option<String>,
    /// "Apple M5 Pro" (machdep.cpu.brand_string).
    pub chip: Option<String>,
    /// "27.2.1" and "26B131".
    pub os_version: Option<String>,
    pub os_build: Option<String>,
    pub cores: Vec<CoreKindSpec>,
    pub logical_cpus: i64,
    pub gpu_name: Option<String>,
    pub gpu_cores: Option<i64>,
    pub gpu_max_mhz: Option<f64>,
    pub memory: u64,
    /// "LPDDR5", from the device tree.
    pub memory_type: Option<String>,
    /// The most memory the GPU may wire down, in megabytes (`iogpu.wired_limit_mb`): 0 leaves it
    /// to macOS. What caps the size of a model run on the GPU.
    pub gpu_wire_limit_mb: Option<u64>,
    pub battery: Option<BatterySpecs>,
}

/// The battery's capacities in milliamp-hours, as its gauge reports them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BatterySpecs {
    pub design_mah: i64,
    /// What a full charge holds now.
    pub full_mah: Option<i64>,
}

/// What changes on a Mac that is otherwise read once: the GPU's memory limit, the battery's
/// capacity.
pub fn refresh(specs: &mut MacSpecs) {
    specs.gpu_wire_limit_mb = gpu_wire_limit_mb();
    specs.battery = battery();
}

/// A string property of a device-tree entry, trimmed; None when missing or empty.
fn device_string(path: &str, key: &str) -> Option<String> {
    let entry = ioreg::from_path(path);
    let value = (entry != 0).then(|| ioreg::property(entry, key)).flatten().and_then(|v| v.data_string()).map(|s| s.trim().to_string());
    ioreg::release(entry);
    value.filter(|s| !s.is_empty())
}

/// What the Overview calls the Mac by, as About This Mac does: its name, "MacBook Pro", and
/// under it what tells it apart, "14-inch · M5 Pro · 24 GB · macOS 27.2.1".
#[derive(Clone, Debug, PartialEq)]
pub struct MacTitle {
    pub name: String,
    pub details: String,
}

/// Three cheap lookups, without the rest of `read`.
pub fn mac_title() -> Option<MacTitle> {
    let product = device_string("IODeviceTree:/product", "product-name").or_else(|| sysctl::string("hw.model").filter(|s| !s.is_empty()))?;
    let memory = sysctl::int("hw.memsize").filter(|m| *m > 0).map(|m| crate::format::capacity(m as u64));
    let os = sysctl::string("kern.osproductversion").filter(|s| !s.is_empty()).map(|v| format!("macOS {v}"));
    Some(title_from(&product, memory, os))
}

/// Splits Apple's "MacBook Pro (14-inch, M5 Pro)" into the name and the parts in brackets, and
/// adds the memory and macOS to those parts.
pub fn title_from(product: &str, memory: Option<String>, os: Option<String>) -> MacTitle {
    let (name, inner) = match product.strip_suffix(')').and_then(|p| p.split_once(" (")) {
        Some((name, inner)) => (name.trim(), inner),
        None => (product.trim(), ""),
    };
    let parts = inner.split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from);
    let details = parts.chain(memory).chain(os).collect::<Vec<_>>().join(" · ");
    MacTitle { name: name.to_string(), details }
}

pub fn read() -> MacSpecs {
    let mut specs = MacSpecs {
        model_name: device_string("IODeviceTree:/product", "product-name"),
        identifier: sysctl::string("hw.model").filter(|s| !s.is_empty()),
        chip: sysctl::string("machdep.cpu.brand_string").filter(|s| !s.is_empty()),
        os_version: sysctl::string("kern.osproductversion").filter(|s| !s.is_empty()),
        os_build: sysctl::string("kern.osversion").filter(|s| !s.is_empty()),
        cores: core_kinds(),
        logical_cpus: sysctl::int("hw.logicalcpu").unwrap_or(0),
        memory: sysctl::int("hw.memsize").unwrap_or(0).max(0) as u64,
        memory_type: device_string("IODeviceTree:/chosen", "dram-type"),
        gpu_wire_limit_mb: gpu_wire_limit_mb(),
        battery: battery(),
        ..Default::default()
    };
    let (top, gpu_top) = crate::ioreport::ChipSampler::new().top_speeds();
    for kind in &mut specs.cores {
        kind.max_mhz = top.iter().find(|(k, _)| k.label().eq_ignore_ascii_case(&kind.name)).map(|(_, mhz)| *mhz);
    }
    if specs.cores.len() == 1 && top.len() == 1 {
        specs.cores[0].max_mhz = Some(top[0].1);
    }
    specs.gpu_max_mhz = gpu_top;
    ioreg::for_each("IOAccelerator", |entry| {
        if specs.gpu_name.is_none() {
            specs.gpu_name = ioreg::property(entry, "model").and_then(|v| v.data_string()).filter(|s| !s.is_empty());
        }
        if specs.gpu_cores.is_none() {
            specs.gpu_cores = ioreg::property(entry, "gpu-core-count").as_ref().and_then(Value::as_i64).filter(|&n| n > 0);
        }
    });
    specs
}

/// Each kind of core, fastest first (hw.perflevelN); a Mac with one kind lists it once.
fn core_kinds() -> Vec<CoreKindSpec> {
    let levels = sysctl::int("hw.nperflevels").unwrap_or(0);
    let mut kinds: Vec<CoreKindSpec> = (0..levels)
        .filter_map(|i| {
            let count = sysctl::int(&format!("hw.perflevel{i}.physicalcpu")).filter(|&n| n > 0)?;
            Some(CoreKindSpec {
                name: sysctl::string(&format!("hw.perflevel{i}.name")).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Level {i}")),
                count,
                l2_cache: sysctl::int(&format!("hw.perflevel{i}.l2cachesize")).filter(|&n| n > 0).map(|n| n as u64),
                cores_per_l2: sysctl::int(&format!("hw.perflevel{i}.cpusperl2")).filter(|&n| n > 0),
                max_mhz: None,
            })
        })
        .collect();
    if kinds.is_empty() && let Some(count) = sysctl::int("hw.physicalcpu").filter(|&n| n > 0) {
        kinds.push(CoreKindSpec { name: String::new(), count, l2_cache: sysctl::int("hw.l2cachesize").filter(|&n| n > 0).map(|n| n as u64), cores_per_l2: sysctl::int("hw.cpusperl2").filter(|&n| n > 0), max_mhz: None });
    }
    kinds
}

/// The GPU's memory limit in megabytes; None where this macOS doesn't say.
pub fn gpu_wire_limit_mb() -> Option<u64> {
    sysctl::int("iogpu.wired_limit_mb").and_then(|v| u64::try_from(v).ok())
}

fn battery() -> Option<BatterySpecs> {
    let service = ioreg::service("AppleSmartBattery");
    if service == 0 {
        return None;
    }
    let props = ioreg::properties(service);
    ioreg::release(service);
    battery_specs(&props)
}

/// The capacities from the smart battery's properties. Current macOS keeps them in a
/// `BatteryData` dictionary; older releases put them at the top level.
pub fn battery_specs(props: &Dict) -> Option<BatterySpecs> {
    let empty = Dict::new();
    let data = props.dict("BatteryData").unwrap_or(&empty);
    let number = |key: &str| data.i64(key).or(props.i64(key)).filter(|&n| n > 0);
    Some(BatterySpecs { design_mah: number("DesignCapacity")?, full_mah: number("AppleRawMaxCapacity").or(number("FullChargeCapacity")).or(number("NominalChargeCapacity")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cores_make_clusters_of_the_size_that_shares_an_l2() {
        let kind = |count, per| CoreKindSpec { count, cores_per_l2: per, ..Default::default() };
        assert_eq!(kind(10, Some(5)).clusters(), Some(2));
        assert_eq!(kind(6, Some(4)).clusters(), Some(2), "a part-filled cluster counts");
        assert_eq!(kind(4, None).clusters(), None, "no size read");
        assert_eq!(kind(4, Some(0)).clusters(), None);
    }

    #[test]
    fn this_macs_cluster_size_is_read() {
        // Where macOS reports a cluster size it is the one the sysctl names.
        if let Some(first) = core_kinds().first() {
            assert_eq!(first.cores_per_l2, sysctl::int("hw.perflevel0.cpusperl2").filter(|&n| n > 0));
        }
    }
}
