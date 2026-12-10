#[allow(unused_imports)]
pub use progenitor_client::{ByteStream, ClientInfo, Error, ResponseValue};
#[allow(unused_imports)]
use progenitor_client::{encode_path, ClientHooks, OperationInfo, RequestBuilderExt};
/// Types used as operation parameters and responses.
#[allow(clippy::all)]
pub mod types {
    /// Error types.
    pub mod error {
        /// Error from a `TryFrom` or `FromStr` implementation.
        pub struct ConversionError(::std::borrow::Cow<'static, str>);
        impl ::std::error::Error for ConversionError {}
        impl ::std::fmt::Display for ConversionError {
            fn fmt(
                &self,
                f: &mut ::std::fmt::Formatter<'_>,
            ) -> Result<(), ::std::fmt::Error> {
                ::std::fmt::Display::fmt(&self.0, f)
            }
        }
        impl ::std::fmt::Debug for ConversionError {
            fn fmt(
                &self,
                f: &mut ::std::fmt::Formatter<'_>,
            ) -> Result<(), ::std::fmt::Error> {
                ::std::fmt::Debug::fmt(&self.0, f)
            }
        }
        impl From<&'static str> for ConversionError {
            fn from(value: &'static str) -> Self {
                Self(value.into())
            }
        }
        impl From<String> for ConversionError {
            fn from(value: String) -> Self {
                Self(value.into())
            }
        }
    }
    ///Modifier for an ARM register (aarch64)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Modifier for an ARM register (aarch64)",
    ///  "type": "object",
    ///  "required": [
    ///    "addr",
    ///    "bitmap"
    ///  ],
    ///  "properties": {
    ///    "addr": {
    ///      "description": "64-bit register address as hex, binary, or decimal string (e.g., \"0x0\", \"0b0\", \"0\")",
    ///      "type": "string"
    ///    },
    ///    "bitmap": {
    ///      "description": "128-bit bitmap string defining which bits to modify. Format is \"0b\" followed by up to 128 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Underscores can be used for readability. Example \"0b0000000000000000000000000000000000000000000000000000000000000001\"",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct ArmRegisterModifier {
        ///64-bit register address as hex, binary, or decimal string (e.g., "0x0", "0b0", "0")
        pub addr: ::std::string::String,
        ///128-bit bitmap string defining which bits to modify. Format is "0b" followed by up to 128 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Underscores can be used for readability. Example "0b0000000000000000000000000000000000000000000000000000000000000001"
        pub bitmap: ::std::string::String,
    }
    impl ::std::convert::From<&ArmRegisterModifier> for ArmRegisterModifier {
        fn from(value: &ArmRegisterModifier) -> Self {
            value.clone()
        }
    }
    impl ArmRegisterModifier {
        pub fn builder() -> builder::ArmRegisterModifier {
            Default::default()
        }
    }
    ///Balloon device descriptor.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Balloon device descriptor.",
    ///  "type": "object",
    ///  "required": [
    ///    "amount_mib",
    ///    "deflate_on_oom"
    ///  ],
    ///  "properties": {
    ///    "amount_mib": {
    ///      "description": "Target balloon size in MiB.",
    ///      "type": "integer"
    ///    },
    ///    "deflate_on_oom": {
    ///      "description": "Whether the balloon should deflate when the guest has memory pressure.",
    ///      "type": "boolean"
    ///    },
    ///    "free_page_hinting": {
    ///      "description": "Whether the free page hinting feature is enabled.",
    ///      "type": "boolean"
    ///    },
    ///    "free_page_reporting": {
    ///      "description": "Whether the free page reporting feature is enabled.",
    ///      "type": "boolean"
    ///    },
    ///    "stats_polling_interval_s": {
    ///      "description": "Interval in seconds between refreshing statistics. A non-zero value will enable the statistics. Defaults to 0.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Balloon {
        ///Target balloon size in MiB.
        pub amount_mib: i64,
        ///Whether the balloon should deflate when the guest has memory pressure.
        pub deflate_on_oom: bool,
        ///Whether the free page hinting feature is enabled.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub free_page_hinting: ::std::option::Option<bool>,
        ///Whether the free page reporting feature is enabled.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub free_page_reporting: ::std::option::Option<bool>,
        ///Interval in seconds between refreshing statistics. A non-zero value will enable the statistics. Defaults to 0.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub stats_polling_interval_s: ::std::option::Option<i64>,
    }
    impl ::std::convert::From<&Balloon> for Balloon {
        fn from(value: &Balloon) -> Self {
            value.clone()
        }
    }
    impl Balloon {
        pub fn builder() -> builder::Balloon {
            Default::default()
        }
    }
    ///Describes the free page hinting status.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the free page hinting status.",
    ///  "type": "object",
    ///  "required": [
    ///    "host_cmd"
    ///  ],
    ///  "properties": {
    ///    "guest_cmd": {
    ///      "description": "The last command provided by the guest.",
    ///      "type": "integer"
    ///    },
    ///    "host_cmd": {
    ///      "description": "The last command issued by the host.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BalloonHintingStatus {
        ///The last command provided by the guest.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub guest_cmd: ::std::option::Option<i64>,
        ///The last command issued by the host.
        pub host_cmd: i64,
    }
    impl ::std::convert::From<&BalloonHintingStatus> for BalloonHintingStatus {
        fn from(value: &BalloonHintingStatus) -> Self {
            value.clone()
        }
    }
    impl BalloonHintingStatus {
        pub fn builder() -> builder::BalloonHintingStatus {
            Default::default()
        }
    }
    ///Command used to start a free page hinting run.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Command used to start a free page hinting run.",
    ///  "type": "object",
    ///  "properties": {
    ///    "acknowledge_on_stop": {
    ///      "description": "If Firecracker should automatically acknowledge when the guest submits a done cmd.",
    ///      "type": "boolean"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BalloonStartCmd {
        ///If Firecracker should automatically acknowledge when the guest submits a done cmd.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub acknowledge_on_stop: ::std::option::Option<bool>,
    }
    impl ::std::convert::From<&BalloonStartCmd> for BalloonStartCmd {
        fn from(value: &BalloonStartCmd) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for BalloonStartCmd {
        fn default() -> Self {
            Self {
                acknowledge_on_stop: Default::default(),
            }
        }
    }
    impl BalloonStartCmd {
        pub fn builder() -> builder::BalloonStartCmd {
            Default::default()
        }
    }
    ///Describes the balloon device statistics.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the balloon device statistics.",
    ///  "type": "object",
    ///  "required": [
    ///    "actual_mib",
    ///    "actual_pages",
    ///    "target_mib",
    ///    "target_pages"
    ///  ],
    ///  "properties": {
    ///    "actual_mib": {
    ///      "description": "Actual amount of memory (in MiB) the device is holding.",
    ///      "type": "integer"
    ///    },
    ///    "actual_pages": {
    ///      "description": "Actual number of pages the device is holding.",
    ///      "type": "integer"
    ///    },
    ///    "alloc_stall": {
    ///      "description": "Counter of Allocation enter a slow path to gain more memory page. The reclaim/scan metrics can reveal what is actually happening.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "async_reclaim": {
    ///      "description": "Amount of memory reclaimed asynchronously.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "async_scan": {
    ///      "description": "Amount of memory scanned asynchronously.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "available_memory": {
    ///      "description": "An estimate of how much memory is available (in bytes) for starting new applications, without pushing the system to swap.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "direct_reclaim": {
    ///      "description": "Amount of memory reclaimed directly.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "direct_scan": {
    ///      "description": "Amount of memory scanned directly.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "disk_caches": {
    ///      "description": "The amount of memory, in bytes, that can be quickly reclaimed without additional I/O. Typically these pages are used for caching files from disk.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "free_memory": {
    ///      "description": "The amount of memory not being used for any purpose (in bytes).",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "hugetlb_allocations": {
    ///      "description": "The number of successful hugetlb page allocations in the guest.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "hugetlb_failures": {
    ///      "description": "The number of failed hugetlb page allocations in the guest.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "major_faults": {
    ///      "description": "The number of major page faults that have occurred.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "minor_faults": {
    ///      "description": "The number of minor page faults that have occurred.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "oom_kill": {
    ///      "description": "OOM killer invocations, indicating critical memory pressure.",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "swap_in": {
    ///      "description": "The amount of memory that has been swapped in (in bytes).",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "swap_out": {
    ///      "description": "The amount of memory that has been swapped out to disk (in bytes).",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    },
    ///    "target_mib": {
    ///      "description": "Target amount of memory (in MiB) the device aims to hold.",
    ///      "type": "integer"
    ///    },
    ///    "target_pages": {
    ///      "description": "Target number of pages the device aims to hold.",
    ///      "type": "integer"
    ///    },
    ///    "total_memory": {
    ///      "description": "The total amount of memory available (in bytes).",
    ///      "type": "integer",
    ///      "format": "int64"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BalloonStats {
        ///Actual amount of memory (in MiB) the device is holding.
        pub actual_mib: i64,
        ///Actual number of pages the device is holding.
        pub actual_pages: i64,
        ///Counter of Allocation enter a slow path to gain more memory page. The reclaim/scan metrics can reveal what is actually happening.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub alloc_stall: ::std::option::Option<i64>,
        ///Amount of memory reclaimed asynchronously.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub async_reclaim: ::std::option::Option<i64>,
        ///Amount of memory scanned asynchronously.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub async_scan: ::std::option::Option<i64>,
        ///An estimate of how much memory is available (in bytes) for starting new applications, without pushing the system to swap.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub available_memory: ::std::option::Option<i64>,
        ///Amount of memory reclaimed directly.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub direct_reclaim: ::std::option::Option<i64>,
        ///Amount of memory scanned directly.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub direct_scan: ::std::option::Option<i64>,
        ///The amount of memory, in bytes, that can be quickly reclaimed without additional I/O. Typically these pages are used for caching files from disk.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub disk_caches: ::std::option::Option<i64>,
        ///The amount of memory not being used for any purpose (in bytes).
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub free_memory: ::std::option::Option<i64>,
        ///The number of successful hugetlb page allocations in the guest.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub hugetlb_allocations: ::std::option::Option<i64>,
        ///The number of failed hugetlb page allocations in the guest.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub hugetlb_failures: ::std::option::Option<i64>,
        ///The number of major page faults that have occurred.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub major_faults: ::std::option::Option<i64>,
        ///The number of minor page faults that have occurred.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub minor_faults: ::std::option::Option<i64>,
        ///OOM killer invocations, indicating critical memory pressure.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub oom_kill: ::std::option::Option<i64>,
        ///The amount of memory that has been swapped in (in bytes).
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub swap_in: ::std::option::Option<i64>,
        ///The amount of memory that has been swapped out to disk (in bytes).
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub swap_out: ::std::option::Option<i64>,
        ///Target amount of memory (in MiB) the device aims to hold.
        pub target_mib: i64,
        ///Target number of pages the device aims to hold.
        pub target_pages: i64,
        ///The total amount of memory available (in bytes).
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub total_memory: ::std::option::Option<i64>,
    }
    impl ::std::convert::From<&BalloonStats> for BalloonStats {
        fn from(value: &BalloonStats) -> Self {
            value.clone()
        }
    }
    impl BalloonStats {
        pub fn builder() -> builder::BalloonStats {
            Default::default()
        }
    }
    ///Update the statistics polling interval, with the first statistics update scheduled immediately. Statistics cannot be turned on/off after boot.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Update the statistics polling interval, with the first statistics update scheduled immediately. Statistics cannot be turned on/off after boot.",
    ///  "type": "object",
    ///  "required": [
    ///    "stats_polling_interval_s"
    ///  ],
    ///  "properties": {
    ///    "stats_polling_interval_s": {
    ///      "description": "Interval in seconds between refreshing statistics.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BalloonStatsUpdate {
        ///Interval in seconds between refreshing statistics.
        pub stats_polling_interval_s: i64,
    }
    impl ::std::convert::From<&BalloonStatsUpdate> for BalloonStatsUpdate {
        fn from(value: &BalloonStatsUpdate) -> Self {
            value.clone()
        }
    }
    impl BalloonStatsUpdate {
        pub fn builder() -> builder::BalloonStatsUpdate {
            Default::default()
        }
    }
    ///Balloon device descriptor.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Balloon device descriptor.",
    ///  "type": "object",
    ///  "required": [
    ///    "amount_mib"
    ///  ],
    ///  "properties": {
    ///    "amount_mib": {
    ///      "description": "Target balloon size in MiB.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BalloonUpdate {
        ///Target balloon size in MiB.
        pub amount_mib: i64,
    }
    impl ::std::convert::From<&BalloonUpdate> for BalloonUpdate {
        fn from(value: &BalloonUpdate) -> Self {
            value.clone()
        }
    }
    impl BalloonUpdate {
        pub fn builder() -> builder::BalloonUpdate {
            Default::default()
        }
    }
    ///Boot source descriptor.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Boot source descriptor.",
    ///  "type": "object",
    ///  "required": [
    ///    "kernel_image_path"
    ///  ],
    ///  "properties": {
    ///    "boot_args": {
    ///      "description": "Kernel boot arguments",
    ///      "type": "string"
    ///    },
    ///    "initrd_path": {
    ///      "description": "Host level path to the initrd image used to boot the guest",
    ///      "type": "string"
    ///    },
    ///    "kernel_image_path": {
    ///      "description": "Host level path to the kernel image used to boot the guest",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct BootSource {
        ///Kernel boot arguments
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub boot_args: ::std::option::Option<::std::string::String>,
        ///Host level path to the initrd image used to boot the guest
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub initrd_path: ::std::option::Option<::std::string::String>,
        ///Host level path to the kernel image used to boot the guest
        pub kernel_image_path: ::std::string::String,
    }
    impl ::std::convert::From<&BootSource> for BootSource {
        fn from(value: &BootSource) -> Self {
            value.clone()
        }
    }
    impl BootSource {
        pub fn builder() -> builder::BootSource {
            Default::default()
        }
    }
    ///The CPU configuration template defines a set of bit maps as modifiers of flags accessed by register to be disabled/enabled for the microvm.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The CPU configuration template defines a set of bit maps as modifiers of flags accessed by register to be disabled/enabled for the microvm.",
    ///  "type": "object",
    ///  "properties": {
    ///    "cpuid_modifiers": {
    ///      "description": "A collection of CPUID leaf modifiers (x86_64 only)",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/CpuidLeafModifier"
    ///      }
    ///    },
    ///    "kvm_capabilities": {
    ///      "description": "A collection of KVM capabilities to be added or removed (both x86_64 and aarch64)",
    ///      "type": "array",
    ///      "items": {
    ///        "description": "KVM capability as a numeric string. Prefix with '!' to remove capability. Example \"121\" (add) or \"!121\" (remove)",
    ///        "type": "string"
    ///      }
    ///    },
    ///    "msr_modifiers": {
    ///      "description": "A collection of model specific register modifiers (x86_64 only)",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/MsrModifier"
    ///      }
    ///    },
    ///    "reg_modifiers": {
    ///      "description": "A collection of register modifiers (aarch64 only)",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/ArmRegisterModifier"
    ///      }
    ///    },
    ///    "vcpu_features": {
    ///      "description": "A collection of vCPU features to be modified (aarch64 only)",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/VcpuFeatures"
    ///      }
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct CpuConfig {
        ///A collection of CPUID leaf modifiers (x86_64 only)
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub cpuid_modifiers: ::std::vec::Vec<CpuidLeafModifier>,
        ///A collection of KVM capabilities to be added or removed (both x86_64 and aarch64)
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub kvm_capabilities: ::std::vec::Vec<::std::string::String>,
        ///A collection of model specific register modifiers (x86_64 only)
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub msr_modifiers: ::std::vec::Vec<MsrModifier>,
        ///A collection of register modifiers (aarch64 only)
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub reg_modifiers: ::std::vec::Vec<ArmRegisterModifier>,
        ///A collection of vCPU features to be modified (aarch64 only)
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub vcpu_features: ::std::vec::Vec<VcpuFeatures>,
    }
    impl ::std::convert::From<&CpuConfig> for CpuConfig {
        fn from(value: &CpuConfig) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for CpuConfig {
        fn default() -> Self {
            Self {
                cpuid_modifiers: Default::default(),
                kvm_capabilities: Default::default(),
                msr_modifiers: Default::default(),
                reg_modifiers: Default::default(),
                vcpu_features: Default::default(),
            }
        }
    }
    impl CpuConfig {
        pub fn builder() -> builder::CpuConfig {
            Default::default()
        }
    }
    ///The CPU Template defines a set of flags to be disabled from the microvm so that the features exposed to the guest are the same as in the selected instance type. This parameter has been deprecated and it will be removed in future Firecracker release.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The CPU Template defines a set of flags to be disabled from the microvm so that the features exposed to the guest are the same as in the selected instance type. This parameter has been deprecated and it will be removed in future Firecracker release.",
    ///  "default": "None",
    ///  "type": "string",
    ///  "enum": [
    ///    "C3",
    ///    "T2",
    ///    "T2S",
    ///    "T2CL",
    ///    "T2A",
    ///    "V1N1",
    ///    "None"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum CpuTemplate {
        C3,
        T2,
        #[serde(rename = "T2S")]
        T2s,
        #[serde(rename = "T2CL")]
        T2cl,
        #[serde(rename = "T2A")]
        T2a,
        #[serde(rename = "V1N1")]
        V1n1,
        None,
    }
    impl ::std::convert::From<&Self> for CpuTemplate {
        fn from(value: &CpuTemplate) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for CpuTemplate {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::C3 => f.write_str("C3"),
                Self::T2 => f.write_str("T2"),
                Self::T2s => f.write_str("T2S"),
                Self::T2cl => f.write_str("T2CL"),
                Self::T2a => f.write_str("T2A"),
                Self::V1n1 => f.write_str("V1N1"),
                Self::None => f.write_str("None"),
            }
        }
    }
    impl ::std::str::FromStr for CpuTemplate {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "C3" => Ok(Self::C3),
                "T2" => Ok(Self::T2),
                "T2S" => Ok(Self::T2s),
                "T2CL" => Ok(Self::T2cl),
                "T2A" => Ok(Self::T2a),
                "V1N1" => Ok(Self::V1n1),
                "None" => Ok(Self::None),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for CpuTemplate {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for CpuTemplate {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for CpuTemplate {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::default::Default for CpuTemplate {
        fn default() -> Self {
            CpuTemplate::None
        }
    }
    ///Modifier for a CPUID leaf and subleaf (x86_64)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Modifier for a CPUID leaf and subleaf (x86_64)",
    ///  "type": "object",
    ///  "required": [
    ///    "flags",
    ///    "leaf",
    ///    "modifiers",
    ///    "subleaf"
    ///  ],
    ///  "properties": {
    ///    "flags": {
    ///      "description": "KVM feature flags for this leaf-subleaf",
    ///      "type": "integer",
    ///      "format": "int32"
    ///    },
    ///    "leaf": {
    ///      "description": "CPUID leaf index as hex, binary, or decimal string (e.g., \"0x0\", \"0b0\", \"0\"))",
    ///      "type": "string"
    ///    },
    ///    "modifiers": {
    ///      "description": "Register modifiers for this CPUID leaf",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/CpuidRegisterModifier"
    ///      }
    ///    },
    ///    "subleaf": {
    ///      "description": "CPUID subleaf index as hex, binary, or decimal string (e.g., \"0x0\", \"0b0\", \"0\")",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct CpuidLeafModifier {
        ///KVM feature flags for this leaf-subleaf
        pub flags: i32,
        ///CPUID leaf index as hex, binary, or decimal string (e.g., "0x0", "0b0", "0"))
        pub leaf: ::std::string::String,
        ///Register modifiers for this CPUID leaf
        pub modifiers: ::std::vec::Vec<CpuidRegisterModifier>,
        ///CPUID subleaf index as hex, binary, or decimal string (e.g., "0x0", "0b0", "0")
        pub subleaf: ::std::string::String,
    }
    impl ::std::convert::From<&CpuidLeafModifier> for CpuidLeafModifier {
        fn from(value: &CpuidLeafModifier) -> Self {
            value.clone()
        }
    }
    impl CpuidLeafModifier {
        pub fn builder() -> builder::CpuidLeafModifier {
            Default::default()
        }
    }
    ///Modifier for a specific CPUID register within a leaf (x86_64)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Modifier for a specific CPUID register within a leaf (x86_64)",
    ///  "type": "object",
    ///  "required": [
    ///    "bitmap",
    ///    "register"
    ///  ],
    ///  "properties": {
    ///    "bitmap": {
    ///      "description": "32-bit bitmap string defining which bits to modify. Format is \"0b\" followed by 32 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Example \"0b00000000000000000000000000000001\" or \"0bxxxxxxxxxxxxxxxxxxxxxxxxxxxx0001\"",
    ///      "type": "string"
    ///    },
    ///    "register": {
    ///      "description": "Target CPUID register name",
    ///      "type": "string",
    ///      "enum": [
    ///        "eax",
    ///        "ebx",
    ///        "ecx",
    ///        "edx"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct CpuidRegisterModifier {
        ///32-bit bitmap string defining which bits to modify. Format is "0b" followed by 32 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Example "0b00000000000000000000000000000001" or "0bxxxxxxxxxxxxxxxxxxxxxxxxxxxx0001"
        pub bitmap: ::std::string::String,
        ///Target CPUID register name
        pub register: CpuidRegisterModifierRegister,
    }
    impl ::std::convert::From<&CpuidRegisterModifier> for CpuidRegisterModifier {
        fn from(value: &CpuidRegisterModifier) -> Self {
            value.clone()
        }
    }
    impl CpuidRegisterModifier {
        pub fn builder() -> builder::CpuidRegisterModifier {
            Default::default()
        }
    }
    ///Target CPUID register name
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Target CPUID register name",
    ///  "type": "string",
    ///  "enum": [
    ///    "eax",
    ///    "ebx",
    ///    "ecx",
    ///    "edx"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum CpuidRegisterModifierRegister {
        #[serde(rename = "eax")]
        Eax,
        #[serde(rename = "ebx")]
        Ebx,
        #[serde(rename = "ecx")]
        Ecx,
        #[serde(rename = "edx")]
        Edx,
    }
    impl ::std::convert::From<&Self> for CpuidRegisterModifierRegister {
        fn from(value: &CpuidRegisterModifierRegister) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for CpuidRegisterModifierRegister {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Eax => f.write_str("eax"),
                Self::Ebx => f.write_str("ebx"),
                Self::Ecx => f.write_str("ecx"),
                Self::Edx => f.write_str("edx"),
            }
        }
    }
    impl ::std::str::FromStr for CpuidRegisterModifierRegister {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "eax" => Ok(Self::Eax),
                "ebx" => Ok(Self::Ebx),
                "ecx" => Ok(Self::Ecx),
                "edx" => Ok(Self::Edx),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for CpuidRegisterModifierRegister {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String>
    for CpuidRegisterModifierRegister {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String>
    for CpuidRegisterModifierRegister {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///`Drive`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "required": [
    ///    "drive_id",
    ///    "is_root_device"
    ///  ],
    ///  "properties": {
    ///    "cache_type": {
    ///      "description": "Represents the caching strategy for the block device.",
    ///      "default": "Unsafe",
    ///      "type": "string",
    ///      "enum": [
    ///        "Unsafe",
    ///        "Writeback"
    ///      ]
    ///    },
    ///    "drive_id": {
    ///      "type": "string"
    ///    },
    ///    "io_engine": {
    ///      "description": "Type of the IO engine used by the device. \"Async\" is supported on host kernels newer than 5.10.51. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///      "default": "Sync",
    ///      "type": "string",
    ///      "enum": [
    ///        "Sync",
    ///        "Async"
    ///      ]
    ///    },
    ///    "is_read_only": {
    ///      "description": "Is block read only. This field is required for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///      "type": "boolean"
    ///    },
    ///    "is_root_device": {
    ///      "type": "boolean"
    ///    },
    ///    "partuuid": {
    ///      "description": "Represents the unique id of the boot partition of this device. It is optional and it will be taken into account only if the is_root_device field is true.",
    ///      "type": "string"
    ///    },
    ///    "path_on_host": {
    ///      "description": "Host level path for the guest drive. This field is required for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///      "type": "string"
    ///    },
    ///    "rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    },
    ///    "socket": {
    ///      "description": "Path to the socket of vhost-user-block backend. This field is required for vhost-user-block config should be omitted for virtio-block configuration.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Drive {
        ///Represents the caching strategy for the block device.
        #[serde(default = "defaults::drive_cache_type")]
        pub cache_type: DriveCacheType,
        pub drive_id: ::std::string::String,
        ///Type of the IO engine used by the device. "Async" is supported on host kernels newer than 5.10.51. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.
        #[serde(default = "defaults::drive_io_engine")]
        pub io_engine: DriveIoEngine,
        ///Is block read only. This field is required for virtio-block config and should be omitted for vhost-user-block configuration.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub is_read_only: ::std::option::Option<bool>,
        pub is_root_device: bool,
        ///Represents the unique id of the boot partition of this device. It is optional and it will be taken into account only if the is_root_device field is true.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub partuuid: ::std::option::Option<::std::string::String>,
        ///Host level path for the guest drive. This field is required for virtio-block config and should be omitted for vhost-user-block configuration.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub path_on_host: ::std::option::Option<::std::string::String>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub rate_limiter: ::std::option::Option<RateLimiter>,
        ///Path to the socket of vhost-user-block backend. This field is required for vhost-user-block config should be omitted for virtio-block configuration.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub socket: ::std::option::Option<::std::string::String>,
    }
    impl ::std::convert::From<&Drive> for Drive {
        fn from(value: &Drive) -> Self {
            value.clone()
        }
    }
    impl Drive {
        pub fn builder() -> builder::Drive {
            Default::default()
        }
    }
    ///Represents the caching strategy for the block device.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Represents the caching strategy for the block device.",
    ///  "default": "Unsafe",
    ///  "type": "string",
    ///  "enum": [
    ///    "Unsafe",
    ///    "Writeback"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum DriveCacheType {
        Unsafe,
        Writeback,
    }
    impl ::std::convert::From<&Self> for DriveCacheType {
        fn from(value: &DriveCacheType) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for DriveCacheType {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Unsafe => f.write_str("Unsafe"),
                Self::Writeback => f.write_str("Writeback"),
            }
        }
    }
    impl ::std::str::FromStr for DriveCacheType {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Unsafe" => Ok(Self::Unsafe),
                "Writeback" => Ok(Self::Writeback),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for DriveCacheType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for DriveCacheType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for DriveCacheType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::default::Default for DriveCacheType {
        fn default() -> Self {
            DriveCacheType::Unsafe
        }
    }
    ///Type of the IO engine used by the device. "Async" is supported on host kernels newer than 5.10.51. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Type of the IO engine used by the device. \"Async\" is supported on host kernels newer than 5.10.51. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///  "default": "Sync",
    ///  "type": "string",
    ///  "enum": [
    ///    "Sync",
    ///    "Async"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum DriveIoEngine {
        Sync,
        Async,
    }
    impl ::std::convert::From<&Self> for DriveIoEngine {
        fn from(value: &DriveIoEngine) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for DriveIoEngine {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Sync => f.write_str("Sync"),
                Self::Async => f.write_str("Async"),
            }
        }
    }
    impl ::std::str::FromStr for DriveIoEngine {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Sync" => Ok(Self::Sync),
                "Async" => Ok(Self::Async),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for DriveIoEngine {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for DriveIoEngine {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for DriveIoEngine {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::default::Default for DriveIoEngine {
        fn default() -> Self {
            DriveIoEngine::Sync
        }
    }
    ///Defines an entropy device.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines an entropy device.",
    ///  "type": "object",
    ///  "properties": {
    ///    "rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct EntropyDevice {
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub rate_limiter: ::std::option::Option<RateLimiter>,
    }
    impl ::std::convert::From<&EntropyDevice> for EntropyDevice {
        fn from(value: &EntropyDevice) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for EntropyDevice {
        fn default() -> Self {
            Self {
                rate_limiter: Default::default(),
            }
        }
    }
    impl EntropyDevice {
        pub fn builder() -> builder::EntropyDevice {
            Default::default()
        }
    }
    ///`Error`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "properties": {
    ///    "fault_message": {
    ///      "description": "A description of the error condition",
    ///      "readOnly": true,
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Error {
        ///A description of the error condition
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub fault_message: ::std::option::Option<::std::string::String>,
    }
    impl ::std::convert::From<&Error> for Error {
        fn from(value: &Error) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for Error {
        fn default() -> Self {
            Self {
                fault_message: Default::default(),
            }
        }
    }
    impl Error {
        pub fn builder() -> builder::Error {
            Default::default()
        }
    }
    ///Describes the Firecracker version.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the Firecracker version.",
    ///  "type": "object",
    ///  "required": [
    ///    "firecracker_version"
    ///  ],
    ///  "properties": {
    ///    "firecracker_version": {
    ///      "description": "Firecracker build version.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct FirecrackerVersion {
        ///Firecracker build version.
        pub firecracker_version: ::std::string::String,
    }
    impl ::std::convert::From<&FirecrackerVersion> for FirecrackerVersion {
        fn from(value: &FirecrackerVersion) -> Self {
            value.clone()
        }
    }
    impl FirecrackerVersion {
        pub fn builder() -> builder::FirecrackerVersion {
            Default::default()
        }
    }
    ///`FullVmConfiguration`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "properties": {
    ///    "balloon": {
    ///      "$ref": "#/components/schemas/Balloon"
    ///    },
    ///    "boot-source": {
    ///      "$ref": "#/components/schemas/BootSource"
    ///    },
    ///    "cpu-config": {
    ///      "$ref": "#/components/schemas/CpuConfig"
    ///    },
    ///    "drives": {
    ///      "description": "Configurations for all block devices.",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/Drive"
    ///      }
    ///    },
    ///    "entropy": {
    ///      "$ref": "#/components/schemas/EntropyDevice"
    ///    },
    ///    "logger": {
    ///      "$ref": "#/components/schemas/Logger"
    ///    },
    ///    "machine-config": {
    ///      "$ref": "#/components/schemas/MachineConfiguration"
    ///    },
    ///    "memory-hotplug": {
    ///      "$ref": "#/components/schemas/MemoryHotplugConfig"
    ///    },
    ///    "metrics": {
    ///      "$ref": "#/components/schemas/Metrics"
    ///    },
    ///    "mmds-config": {
    ///      "$ref": "#/components/schemas/MmdsConfig"
    ///    },
    ///    "network-interfaces": {
    ///      "description": "Configurations for all net devices.",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/NetworkInterface"
    ///      }
    ///    },
    ///    "pmem": {
    ///      "description": "Configurations for all pmem devices.",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/Pmem"
    ///      }
    ///    },
    ///    "vsock": {
    ///      "$ref": "#/components/schemas/Vsock"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct FullVmConfiguration {
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub balloon: ::std::option::Option<Balloon>,
        #[serde(
            rename = "boot-source",
            default,
            skip_serializing_if = "::std::option::Option::is_none"
        )]
        pub boot_source: ::std::option::Option<BootSource>,
        #[serde(
            rename = "cpu-config",
            default,
            skip_serializing_if = "::std::option::Option::is_none"
        )]
        pub cpu_config: ::std::option::Option<CpuConfig>,
        ///Configurations for all block devices.
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub drives: ::std::vec::Vec<Drive>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub entropy: ::std::option::Option<EntropyDevice>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub logger: ::std::option::Option<Logger>,
        #[serde(
            rename = "machine-config",
            default,
            skip_serializing_if = "::std::option::Option::is_none"
        )]
        pub machine_config: ::std::option::Option<MachineConfiguration>,
        #[serde(
            rename = "memory-hotplug",
            default,
            skip_serializing_if = "::std::option::Option::is_none"
        )]
        pub memory_hotplug: ::std::option::Option<MemoryHotplugConfig>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub metrics: ::std::option::Option<Metrics>,
        #[serde(
            rename = "mmds-config",
            default,
            skip_serializing_if = "::std::option::Option::is_none"
        )]
        pub mmds_config: ::std::option::Option<MmdsConfig>,
        ///Configurations for all net devices.
        #[serde(
            rename = "network-interfaces",
            default,
            skip_serializing_if = "::std::vec::Vec::is_empty"
        )]
        pub network_interfaces: ::std::vec::Vec<NetworkInterface>,
        ///Configurations for all pmem devices.
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub pmem: ::std::vec::Vec<Pmem>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub vsock: ::std::option::Option<Vsock>,
    }
    impl ::std::convert::From<&FullVmConfiguration> for FullVmConfiguration {
        fn from(value: &FullVmConfiguration) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for FullVmConfiguration {
        fn default() -> Self {
            Self {
                balloon: Default::default(),
                boot_source: Default::default(),
                cpu_config: Default::default(),
                drives: Default::default(),
                entropy: Default::default(),
                logger: Default::default(),
                machine_config: Default::default(),
                memory_hotplug: Default::default(),
                metrics: Default::default(),
                mmds_config: Default::default(),
                network_interfaces: Default::default(),
                pmem: Default::default(),
                vsock: Default::default(),
            }
        }
    }
    impl FullVmConfiguration {
        pub fn builder() -> builder::FullVmConfiguration {
            Default::default()
        }
    }
    ///Variant wrapper containing the real action.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Variant wrapper containing the real action.",
    ///  "type": "object",
    ///  "required": [
    ///    "action_type"
    ///  ],
    ///  "properties": {
    ///    "action_type": {
    ///      "description": "Enumeration indicating what type of action is contained in the payload",
    ///      "type": "string",
    ///      "enum": [
    ///        "FlushMetrics",
    ///        "InstanceStart",
    ///        "SendCtrlAltDel"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct InstanceActionInfo {
        ///Enumeration indicating what type of action is contained in the payload
        pub action_type: InstanceActionInfoActionType,
    }
    impl ::std::convert::From<&InstanceActionInfo> for InstanceActionInfo {
        fn from(value: &InstanceActionInfo) -> Self {
            value.clone()
        }
    }
    impl InstanceActionInfo {
        pub fn builder() -> builder::InstanceActionInfo {
            Default::default()
        }
    }
    ///Enumeration indicating what type of action is contained in the payload
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Enumeration indicating what type of action is contained in the payload",
    ///  "type": "string",
    ///  "enum": [
    ///    "FlushMetrics",
    ///    "InstanceStart",
    ///    "SendCtrlAltDel"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum InstanceActionInfoActionType {
        FlushMetrics,
        InstanceStart,
        SendCtrlAltDel,
    }
    impl ::std::convert::From<&Self> for InstanceActionInfoActionType {
        fn from(value: &InstanceActionInfoActionType) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for InstanceActionInfoActionType {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::FlushMetrics => f.write_str("FlushMetrics"),
                Self::InstanceStart => f.write_str("InstanceStart"),
                Self::SendCtrlAltDel => f.write_str("SendCtrlAltDel"),
            }
        }
    }
    impl ::std::str::FromStr for InstanceActionInfoActionType {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "FlushMetrics" => Ok(Self::FlushMetrics),
                "InstanceStart" => Ok(Self::InstanceStart),
                "SendCtrlAltDel" => Ok(Self::SendCtrlAltDel),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for InstanceActionInfoActionType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String>
    for InstanceActionInfoActionType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String>
    for InstanceActionInfoActionType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///Describes MicroVM instance information.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes MicroVM instance information.",
    ///  "type": "object",
    ///  "required": [
    ///    "app_name",
    ///    "id",
    ///    "state",
    ///    "vmm_version"
    ///  ],
    ///  "properties": {
    ///    "app_name": {
    ///      "description": "Application name.",
    ///      "type": "string"
    ///    },
    ///    "id": {
    ///      "description": "MicroVM / instance ID.",
    ///      "type": "string"
    ///    },
    ///    "state": {
    ///      "description": "The current detailed state (Not started, Running, Paused) of the Firecracker instance. This value is read-only for the control-plane.",
    ///      "type": "string",
    ///      "enum": [
    ///        "Not started",
    ///        "Running",
    ///        "Paused"
    ///      ]
    ///    },
    ///    "vmm_version": {
    ///      "description": "MicroVM hypervisor build version.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct InstanceInfo {
        ///Application name.
        pub app_name: ::std::string::String,
        ///MicroVM / instance ID.
        pub id: ::std::string::String,
        ///The current detailed state (Not started, Running, Paused) of the Firecracker instance. This value is read-only for the control-plane.
        pub state: InstanceInfoState,
        ///MicroVM hypervisor build version.
        pub vmm_version: ::std::string::String,
    }
    impl ::std::convert::From<&InstanceInfo> for InstanceInfo {
        fn from(value: &InstanceInfo) -> Self {
            value.clone()
        }
    }
    impl InstanceInfo {
        pub fn builder() -> builder::InstanceInfo {
            Default::default()
        }
    }
    ///The current detailed state (Not started, Running, Paused) of the Firecracker instance. This value is read-only for the control-plane.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The current detailed state (Not started, Running, Paused) of the Firecracker instance. This value is read-only for the control-plane.",
    ///  "type": "string",
    ///  "enum": [
    ///    "Not started",
    ///    "Running",
    ///    "Paused"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum InstanceInfoState {
        #[serde(rename = "Not started")]
        NotStarted,
        Running,
        Paused,
    }
    impl ::std::convert::From<&Self> for InstanceInfoState {
        fn from(value: &InstanceInfoState) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for InstanceInfoState {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::NotStarted => f.write_str("Not started"),
                Self::Running => f.write_str("Running"),
                Self::Paused => f.write_str("Paused"),
            }
        }
    }
    impl ::std::str::FromStr for InstanceInfoState {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Not started" => Ok(Self::NotStarted),
                "Running" => Ok(Self::Running),
                "Paused" => Ok(Self::Paused),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for InstanceInfoState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for InstanceInfoState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for InstanceInfoState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///Describes the configuration option for the logging capability.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the configuration option for the logging capability.",
    ///  "type": "object",
    ///  "properties": {
    ///    "level": {
    ///      "description": "Set the level. The possible values are case-insensitive.",
    ///      "default": "Info",
    ///      "type": "string",
    ///      "enum": [
    ///        "Error",
    ///        "Warning",
    ///        "Info",
    ///        "Debug",
    ///        "Trace",
    ///        "Off"
    ///      ]
    ///    },
    ///    "log_path": {
    ///      "description": "Path to the named pipe or file for the human readable log output.",
    ///      "type": "string"
    ///    },
    ///    "module": {
    ///      "description": "The module path to filter log messages by.",
    ///      "examples": [
    ///        "api_server::request"
    ///      ],
    ///      "type": "string"
    ///    },
    ///    "show_level": {
    ///      "description": "Whether or not to output the level in the logs.",
    ///      "default": false,
    ///      "type": "boolean"
    ///    },
    ///    "show_log_origin": {
    ///      "description": "Whether or not to include the file path and line number of the log's origin.",
    ///      "default": false,
    ///      "type": "boolean"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Logger {
        ///Set the level. The possible values are case-insensitive.
        #[serde(default = "defaults::logger_level")]
        pub level: LoggerLevel,
        ///Path to the named pipe or file for the human readable log output.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub log_path: ::std::option::Option<::std::string::String>,
        ///The module path to filter log messages by.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub module: ::std::option::Option<::std::string::String>,
        ///Whether or not to output the level in the logs.
        #[serde(default)]
        pub show_level: bool,
        ///Whether or not to include the file path and line number of the log's origin.
        #[serde(default)]
        pub show_log_origin: bool,
    }
    impl ::std::convert::From<&Logger> for Logger {
        fn from(value: &Logger) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for Logger {
        fn default() -> Self {
            Self {
                level: defaults::logger_level(),
                log_path: Default::default(),
                module: Default::default(),
                show_level: Default::default(),
                show_log_origin: Default::default(),
            }
        }
    }
    impl Logger {
        pub fn builder() -> builder::Logger {
            Default::default()
        }
    }
    ///Set the level. The possible values are case-insensitive.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Set the level. The possible values are case-insensitive.",
    ///  "default": "Info",
    ///  "type": "string",
    ///  "enum": [
    ///    "Error",
    ///    "Warning",
    ///    "Info",
    ///    "Debug",
    ///    "Trace",
    ///    "Off"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum LoggerLevel {
        Error,
        Warning,
        Info,
        Debug,
        Trace,
        Off,
    }
    impl ::std::convert::From<&Self> for LoggerLevel {
        fn from(value: &LoggerLevel) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for LoggerLevel {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Error => f.write_str("Error"),
                Self::Warning => f.write_str("Warning"),
                Self::Info => f.write_str("Info"),
                Self::Debug => f.write_str("Debug"),
                Self::Trace => f.write_str("Trace"),
                Self::Off => f.write_str("Off"),
            }
        }
    }
    impl ::std::str::FromStr for LoggerLevel {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Error" => Ok(Self::Error),
                "Warning" => Ok(Self::Warning),
                "Info" => Ok(Self::Info),
                "Debug" => Ok(Self::Debug),
                "Trace" => Ok(Self::Trace),
                "Off" => Ok(Self::Off),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for LoggerLevel {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for LoggerLevel {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for LoggerLevel {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::default::Default for LoggerLevel {
        fn default() -> Self {
            LoggerLevel::Info
        }
    }
    ///Describes the number of vCPUs, memory size, SMT capabilities, huge page configuration and the CPU template.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the number of vCPUs, memory size, SMT capabilities, huge page configuration and the CPU template.",
    ///  "type": "object",
    ///  "required": [
    ///    "mem_size_mib",
    ///    "vcpu_count"
    ///  ],
    ///  "properties": {
    ///    "cpu_template": {
    ///      "$ref": "#/components/schemas/CpuTemplate"
    ///    },
    ///    "huge_pages": {
    ///      "description": "Which huge pages configuration (if any) should be used to back guest memory.",
    ///      "type": "string",
    ///      "enum": [
    ///        "None",
    ///        "2M"
    ///      ]
    ///    },
    ///    "mem_size_mib": {
    ///      "description": "Memory size of VM",
    ///      "type": "integer"
    ///    },
    ///    "smt": {
    ///      "description": "Flag for enabling/disabling simultaneous multithreading. Can be enabled only on x86.",
    ///      "default": false,
    ///      "type": "boolean"
    ///    },
    ///    "track_dirty_pages": {
    ///      "description": "Enable dirty page tracking. If this is enabled, then incremental guest memory snapshots can be created. These belong to diff snapshots, which contain, besides the microVM state, only the memory dirtied since a previous snapshot. Full snapshots each contain a full copy of the guest memory.",
    ///      "default": false,
    ///      "type": "boolean"
    ///    },
    ///    "vcpu_count": {
    ///      "description": "Number of vCPUs (either 1 or an even number)",
    ///      "type": "integer",
    ///      "maximum": 32.0,
    ///      "minimum": 1.0
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MachineConfiguration {
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub cpu_template: ::std::option::Option<CpuTemplate>,
        ///Which huge pages configuration (if any) should be used to back guest memory.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub huge_pages: ::std::option::Option<MachineConfigurationHugePages>,
        ///Memory size of VM
        pub mem_size_mib: i64,
        ///Flag for enabling/disabling simultaneous multithreading. Can be enabled only on x86.
        #[serde(default)]
        pub smt: bool,
        ///Enable dirty page tracking. If this is enabled, then incremental guest memory snapshots can be created. These belong to diff snapshots, which contain, besides the microVM state, only the memory dirtied since a previous snapshot. Full snapshots each contain a full copy of the guest memory.
        #[serde(default)]
        pub track_dirty_pages: bool,
        ///Number of vCPUs (either 1 or an even number)
        pub vcpu_count: ::std::num::NonZeroU64,
    }
    impl ::std::convert::From<&MachineConfiguration> for MachineConfiguration {
        fn from(value: &MachineConfiguration) -> Self {
            value.clone()
        }
    }
    impl MachineConfiguration {
        pub fn builder() -> builder::MachineConfiguration {
            Default::default()
        }
    }
    ///Which huge pages configuration (if any) should be used to back guest memory.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Which huge pages configuration (if any) should be used to back guest memory.",
    ///  "type": "string",
    ///  "enum": [
    ///    "None",
    ///    "2M"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum MachineConfigurationHugePages {
        None,
        #[serde(rename = "2M")]
        X2m,
    }
    impl ::std::convert::From<&Self> for MachineConfigurationHugePages {
        fn from(value: &MachineConfigurationHugePages) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for MachineConfigurationHugePages {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::None => f.write_str("None"),
                Self::X2m => f.write_str("2M"),
            }
        }
    }
    impl ::std::str::FromStr for MachineConfigurationHugePages {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "None" => Ok(Self::None),
                "2M" => Ok(Self::X2m),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for MachineConfigurationHugePages {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String>
    for MachineConfigurationHugePages {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String>
    for MachineConfigurationHugePages {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///`MemoryBackend`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "required": [
    ///    "backend_path",
    ///    "backend_type"
    ///  ],
    ///  "properties": {
    ///    "backend_path": {
    ///      "description": "Based on 'backend_type' it is either 1) Path to the file that contains the guest memory to be loaded 2) Path to the UDS where a process is listening for a UFFD initialization control payload and open file descriptor that it can use to serve this process's guest memory page faults",
    ///      "type": "string"
    ///    },
    ///    "backend_type": {
    ///      "type": "string",
    ///      "enum": [
    ///        "File",
    ///        "Uffd"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MemoryBackend {
        ///Based on 'backend_type' it is either 1) Path to the file that contains the guest memory to be loaded 2) Path to the UDS where a process is listening for a UFFD initialization control payload and open file descriptor that it can use to serve this process's guest memory page faults
        pub backend_path: ::std::string::String,
        pub backend_type: MemoryBackendBackendType,
    }
    impl ::std::convert::From<&MemoryBackend> for MemoryBackend {
        fn from(value: &MemoryBackend) -> Self {
            value.clone()
        }
    }
    impl MemoryBackend {
        pub fn builder() -> builder::MemoryBackend {
            Default::default()
        }
    }
    ///`MemoryBackendBackendType`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "string",
    ///  "enum": [
    ///    "File",
    ///    "Uffd"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum MemoryBackendBackendType {
        File,
        Uffd,
    }
    impl ::std::convert::From<&Self> for MemoryBackendBackendType {
        fn from(value: &MemoryBackendBackendType) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for MemoryBackendBackendType {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::File => f.write_str("File"),
                Self::Uffd => f.write_str("Uffd"),
            }
        }
    }
    impl ::std::str::FromStr for MemoryBackendBackendType {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "File" => Ok(Self::File),
                "Uffd" => Ok(Self::Uffd),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for MemoryBackendBackendType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for MemoryBackendBackendType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for MemoryBackendBackendType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///The configuration of the hotpluggable memory device (virtio-mem)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The configuration of the hotpluggable memory device (virtio-mem)",
    ///  "type": "object",
    ///  "properties": {
    ///    "block_size_mib": {
    ///      "description": "(Logical) Block size for the hotpluggable memory in MiB. This will determine the logical granularity of hot-plug memory for the guest. Refer to the device documentation on how to tune this value.",
    ///      "default": 2,
    ///      "type": "integer",
    ///      "minimum": 2.0
    ///    },
    ///    "slot_size_mib": {
    ///      "description": "Slot size for the hotpluggable memory in MiB. This will determine the granularity of hot-plug memory from the host. Refer to the device documentation on how to tune this value.",
    ///      "default": 128,
    ///      "type": "integer",
    ///      "minimum": 128.0
    ///    },
    ///    "total_size_mib": {
    ///      "description": "Total size of the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MemoryHotplugConfig {
        ///(Logical) Block size for the hotpluggable memory in MiB. This will determine the logical granularity of hot-plug memory for the guest. Refer to the device documentation on how to tune this value.
        #[serde(default = "defaults::default_u64::<i64, 2>")]
        pub block_size_mib: i64,
        ///Slot size for the hotpluggable memory in MiB. This will determine the granularity of hot-plug memory from the host. Refer to the device documentation on how to tune this value.
        #[serde(default = "defaults::default_u64::<i64, 128>")]
        pub slot_size_mib: i64,
        ///Total size of the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub total_size_mib: ::std::option::Option<i64>,
    }
    impl ::std::convert::From<&MemoryHotplugConfig> for MemoryHotplugConfig {
        fn from(value: &MemoryHotplugConfig) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for MemoryHotplugConfig {
        fn default() -> Self {
            Self {
                block_size_mib: defaults::default_u64::<i64, 2>(),
                slot_size_mib: defaults::default_u64::<i64, 128>(),
                total_size_mib: Default::default(),
            }
        }
    }
    impl MemoryHotplugConfig {
        pub fn builder() -> builder::MemoryHotplugConfig {
            Default::default()
        }
    }
    ///An update to the size of the hotpluggable memory region.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "An update to the size of the hotpluggable memory region.",
    ///  "type": "object",
    ///  "properties": {
    ///    "requested_size_mib": {
    ///      "description": "New target region size.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MemoryHotplugSizeUpdate {
        ///New target region size.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub requested_size_mib: ::std::option::Option<i64>,
    }
    impl ::std::convert::From<&MemoryHotplugSizeUpdate> for MemoryHotplugSizeUpdate {
        fn from(value: &MemoryHotplugSizeUpdate) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for MemoryHotplugSizeUpdate {
        fn default() -> Self {
            Self {
                requested_size_mib: Default::default(),
            }
        }
    }
    impl MemoryHotplugSizeUpdate {
        pub fn builder() -> builder::MemoryHotplugSizeUpdate {
            Default::default()
        }
    }
    ///The status of the hotpluggable memory device (virtio-mem)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The status of the hotpluggable memory device (virtio-mem)",
    ///  "type": "object",
    ///  "properties": {
    ///    "block_size_mib": {
    ///      "description": "(Logical) Block size for the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    },
    ///    "plugged_size_mib": {
    ///      "description": "Plugged size for the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    },
    ///    "requested_size_mib": {
    ///      "description": "Requested size for the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    },
    ///    "slot_size_mib": {
    ///      "description": "Slot size for the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    },
    ///    "total_size_mib": {
    ///      "description": "Total size of the hotpluggable memory in MiB.",
    ///      "type": "integer"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MemoryHotplugStatus {
        ///(Logical) Block size for the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub block_size_mib: ::std::option::Option<i64>,
        ///Plugged size for the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub plugged_size_mib: ::std::option::Option<i64>,
        ///Requested size for the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub requested_size_mib: ::std::option::Option<i64>,
        ///Slot size for the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub slot_size_mib: ::std::option::Option<i64>,
        ///Total size of the hotpluggable memory in MiB.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub total_size_mib: ::std::option::Option<i64>,
    }
    impl ::std::convert::From<&MemoryHotplugStatus> for MemoryHotplugStatus {
        fn from(value: &MemoryHotplugStatus) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for MemoryHotplugStatus {
        fn default() -> Self {
            Self {
                block_size_mib: Default::default(),
                plugged_size_mib: Default::default(),
                requested_size_mib: Default::default(),
                slot_size_mib: Default::default(),
                total_size_mib: Default::default(),
            }
        }
    }
    impl MemoryHotplugStatus {
        pub fn builder() -> builder::MemoryHotplugStatus {
            Default::default()
        }
    }
    ///Describes the configuration option for the metrics capability.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the configuration option for the metrics capability.",
    ///  "type": "object",
    ///  "required": [
    ///    "metrics_path"
    ///  ],
    ///  "properties": {
    ///    "metrics_path": {
    ///      "description": "Path to the named pipe or file where the JSON-formatted metrics are flushed.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Metrics {
        ///Path to the named pipe or file where the JSON-formatted metrics are flushed.
        pub metrics_path: ::std::string::String,
    }
    impl ::std::convert::From<&Metrics> for Metrics {
        fn from(value: &Metrics) -> Self {
            value.clone()
        }
    }
    impl Metrics {
        pub fn builder() -> builder::Metrics {
            Default::default()
        }
    }
    ///Defines the MMDS configuration.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines the MMDS configuration.",
    ///  "type": "object",
    ///  "required": [
    ///    "network_interfaces"
    ///  ],
    ///  "properties": {
    ///    "imds_compat": {
    ///      "description": "MMDS operates compatibly with EC2 IMDS (i.e. responds \"text/plain\" content regardless of Accept header in requests).",
    ///      "default": false,
    ///      "type": "boolean"
    ///    },
    ///    "ipv4_address": {
    ///      "description": "A valid IPv4 link-local address.",
    ///      "default": "169.254.169.254",
    ///      "type": "string",
    ///      "format": "169.254.([1-9]|[1-9][0-9]|1[0-9][0-9]|2[0-4][0-9]|25[0-4]).([0-9]|[1-9][0-9]|1[0-9][0-9]|2[0-4][0-9]|25[0-5])"
    ///    },
    ///    "network_interfaces": {
    ///      "description": "List of the network interface IDs capable of forwarding packets to the MMDS. Network interface IDs mentioned must be valid at the time of this request. The net device model will reply to HTTP GET requests sent to the MMDS address via the interfaces mentioned. In this case, both ARP requests and TCP segments heading to `ipv4_address` are intercepted by the device model, and do not reach the associated TAP device.",
    ///      "type": "array",
    ///      "items": {
    ///        "type": "string"
    ///      }
    ///    },
    ///    "version": {
    ///      "description": "Enumeration indicating the MMDS version to be configured.",
    ///      "default": "V1",
    ///      "type": "string",
    ///      "enum": [
    ///        "V1",
    ///        "V2"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MmdsConfig {
        ///MMDS operates compatibly with EC2 IMDS (i.e. responds "text/plain" content regardless of Accept header in requests).
        #[serde(default)]
        pub imds_compat: bool,
        ///A valid IPv4 link-local address.
        #[serde(default = "defaults::mmds_config_ipv4_address")]
        pub ipv4_address: ::std::string::String,
        ///List of the network interface IDs capable of forwarding packets to the MMDS. Network interface IDs mentioned must be valid at the time of this request. The net device model will reply to HTTP GET requests sent to the MMDS address via the interfaces mentioned. In this case, both ARP requests and TCP segments heading to `ipv4_address` are intercepted by the device model, and do not reach the associated TAP device.
        pub network_interfaces: ::std::vec::Vec<::std::string::String>,
        ///Enumeration indicating the MMDS version to be configured.
        #[serde(default = "defaults::mmds_config_version")]
        pub version: MmdsConfigVersion,
    }
    impl ::std::convert::From<&MmdsConfig> for MmdsConfig {
        fn from(value: &MmdsConfig) -> Self {
            value.clone()
        }
    }
    impl MmdsConfig {
        pub fn builder() -> builder::MmdsConfig {
            Default::default()
        }
    }
    ///Enumeration indicating the MMDS version to be configured.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Enumeration indicating the MMDS version to be configured.",
    ///  "default": "V1",
    ///  "type": "string",
    ///  "enum": [
    ///    "V1",
    ///    "V2"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum MmdsConfigVersion {
        V1,
        V2,
    }
    impl ::std::convert::From<&Self> for MmdsConfigVersion {
        fn from(value: &MmdsConfigVersion) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for MmdsConfigVersion {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::V1 => f.write_str("V1"),
                Self::V2 => f.write_str("V2"),
            }
        }
    }
    impl ::std::str::FromStr for MmdsConfigVersion {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "V1" => Ok(Self::V1),
                "V2" => Ok(Self::V2),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for MmdsConfigVersion {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for MmdsConfigVersion {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for MmdsConfigVersion {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::default::Default for MmdsConfigVersion {
        fn default() -> Self {
            MmdsConfigVersion::V1
        }
    }
    ///Describes the contents of MMDS in JSON format.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Describes the contents of MMDS in JSON format.",
    ///  "type": "object",
    ///  "additionalProperties": true
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    #[serde(transparent)]
    pub struct MmdsContentsObject(
        pub ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    );
    impl ::std::ops::Deref for MmdsContentsObject {
        type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
        fn deref(
            &self,
        ) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
            &self.0
        }
    }
    impl ::std::convert::From<MmdsContentsObject>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value> {
        fn from(value: MmdsContentsObject) -> Self {
            value.0
        }
    }
    impl ::std::convert::From<&MmdsContentsObject> for MmdsContentsObject {
        fn from(value: &MmdsContentsObject) -> Self {
            value.clone()
        }
    }
    impl ::std::convert::From<
        ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    > for MmdsContentsObject {
        fn from(
            value: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
        ) -> Self {
            Self(value)
        }
    }
    ///Modifier for a model specific register (x86_64)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Modifier for a model specific register (x86_64)",
    ///  "type": "object",
    ///  "required": [
    ///    "addr",
    ///    "bitmap"
    ///  ],
    ///  "properties": {
    ///    "addr": {
    ///      "description": "32-bit MSR address as hex, binary, or decimal string (e.g., \"0x10a\", \"0b100001010\", \"266\")",
    ///      "type": "string"
    ///    },
    ///    "bitmap": {
    ///      "description": "64-bit bitmap string defining which bits to modify. Format is \"0b\" followed by 64 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Underscores can be used for readability. Example \"0b0000000000000000000000000000000000000000000000000000000000000001\"",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct MsrModifier {
        ///32-bit MSR address as hex, binary, or decimal string (e.g., "0x10a", "0b100001010", "266")
        pub addr: ::std::string::String,
        ///64-bit bitmap string defining which bits to modify. Format is "0b" followed by 64 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Underscores can be used for readability. Example "0b0000000000000000000000000000000000000000000000000000000000000001"
        pub bitmap: ::std::string::String,
    }
    impl ::std::convert::From<&MsrModifier> for MsrModifier {
        fn from(value: &MsrModifier) -> Self {
            value.clone()
        }
    }
    impl MsrModifier {
        pub fn builder() -> builder::MsrModifier {
            Default::default()
        }
    }
    ///Defines a network interface.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines a network interface.",
    ///  "type": "object",
    ///  "required": [
    ///    "host_dev_name",
    ///    "iface_id"
    ///  ],
    ///  "properties": {
    ///    "guest_mac": {
    ///      "type": "string"
    ///    },
    ///    "host_dev_name": {
    ///      "description": "Host level path for the guest network interface",
    ///      "type": "string"
    ///    },
    ///    "iface_id": {
    ///      "type": "string"
    ///    },
    ///    "rx_rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    },
    ///    "tx_rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct NetworkInterface {
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub guest_mac: ::std::option::Option<::std::string::String>,
        ///Host level path for the guest network interface
        pub host_dev_name: ::std::string::String,
        pub iface_id: ::std::string::String,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub rx_rate_limiter: ::std::option::Option<RateLimiter>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub tx_rate_limiter: ::std::option::Option<RateLimiter>,
    }
    impl ::std::convert::From<&NetworkInterface> for NetworkInterface {
        fn from(value: &NetworkInterface) -> Self {
            value.clone()
        }
    }
    impl NetworkInterface {
        pub fn builder() -> builder::NetworkInterface {
            Default::default()
        }
    }
    ///Allows for changing the backing TAP device of a network interface during snapshot restore.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Allows for changing the backing TAP device of a network interface during snapshot restore.",
    ///  "type": "object",
    ///  "required": [
    ///    "host_dev_name",
    ///    "iface_id"
    ///  ],
    ///  "properties": {
    ///    "host_dev_name": {
    ///      "description": "The new host device of the interface",
    ///      "type": "string"
    ///    },
    ///    "iface_id": {
    ///      "description": "The name of the interface to modify",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct NetworkOverride {
        ///The new host device of the interface
        pub host_dev_name: ::std::string::String,
        ///The name of the interface to modify
        pub iface_id: ::std::string::String,
    }
    impl ::std::convert::From<&NetworkOverride> for NetworkOverride {
        fn from(value: &NetworkOverride) -> Self {
            value.clone()
        }
    }
    impl NetworkOverride {
        pub fn builder() -> builder::NetworkOverride {
            Default::default()
        }
    }
    ///`PartialDrive`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "required": [
    ///    "drive_id"
    ///  ],
    ///  "properties": {
    ///    "drive_id": {
    ///      "type": "string"
    ///    },
    ///    "path_on_host": {
    ///      "description": "Host level path for the guest drive. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///      "type": "string"
    ///    },
    ///    "rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct PartialDrive {
        pub drive_id: ::std::string::String,
        ///Host level path for the guest drive. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub path_on_host: ::std::option::Option<::std::string::String>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub rate_limiter: ::std::option::Option<RateLimiter>,
    }
    impl ::std::convert::From<&PartialDrive> for PartialDrive {
        fn from(value: &PartialDrive) -> Self {
            value.clone()
        }
    }
    impl PartialDrive {
        pub fn builder() -> builder::PartialDrive {
            Default::default()
        }
    }
    ///Defines a partial network interface structure, used to update the rate limiters for that interface, after microvm start.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines a partial network interface structure, used to update the rate limiters for that interface, after microvm start.",
    ///  "type": "object",
    ///  "required": [
    ///    "iface_id"
    ///  ],
    ///  "properties": {
    ///    "iface_id": {
    ///      "type": "string"
    ///    },
    ///    "rx_rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    },
    ///    "tx_rate_limiter": {
    ///      "$ref": "#/components/schemas/RateLimiter"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct PartialNetworkInterface {
        pub iface_id: ::std::string::String,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub rx_rate_limiter: ::std::option::Option<RateLimiter>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub tx_rate_limiter: ::std::option::Option<RateLimiter>,
    }
    impl ::std::convert::From<&PartialNetworkInterface> for PartialNetworkInterface {
        fn from(value: &PartialNetworkInterface) -> Self {
            value.clone()
        }
    }
    impl PartialNetworkInterface {
        pub fn builder() -> builder::PartialNetworkInterface {
            Default::default()
        }
    }
    ///`Pmem`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "required": [
    ///    "id",
    ///    "path_on_host"
    ///  ],
    ///  "properties": {
    ///    "id": {
    ///      "description": "Identificator for this device.",
    ///      "type": "string"
    ///    },
    ///    "path_on_host": {
    ///      "description": "Host level path for the virtio-pmem device to use as a backing file.",
    ///      "type": "string"
    ///    },
    ///    "read_only": {
    ///      "description": "Flag to map backing file in read-only mode.",
    ///      "type": "boolean"
    ///    },
    ///    "root_device": {
    ///      "description": "Flag to make this device be the root device for VM boot. Setting this flag will fail if there is another device configured to be a root device already.",
    ///      "type": "boolean"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Pmem {
        ///Identificator for this device.
        pub id: ::std::string::String,
        ///Host level path for the virtio-pmem device to use as a backing file.
        pub path_on_host: ::std::string::String,
        ///Flag to map backing file in read-only mode.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub read_only: ::std::option::Option<bool>,
        ///Flag to make this device be the root device for VM boot. Setting this flag will fail if there is another device configured to be a root device already.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub root_device: ::std::option::Option<bool>,
    }
    impl ::std::convert::From<&Pmem> for Pmem {
        fn from(value: &Pmem) -> Self {
            value.clone()
        }
    }
    impl Pmem {
        pub fn builder() -> builder::Pmem {
            Default::default()
        }
    }
    ///Defines an IO rate limiter with independent bytes/s and ops/s limits. Limits are defined by configuring each of the _bandwidth_ and _ops_ token buckets. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines an IO rate limiter with independent bytes/s and ops/s limits. Limits are defined by configuring each of the _bandwidth_ and _ops_ token buckets. This field is optional for virtio-block config and should be omitted for vhost-user-block configuration.",
    ///  "type": "object",
    ///  "properties": {
    ///    "bandwidth": {
    ///      "$ref": "#/components/schemas/TokenBucket"
    ///    },
    ///    "ops": {
    ///      "$ref": "#/components/schemas/TokenBucket"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct RateLimiter {
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub bandwidth: ::std::option::Option<TokenBucket>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub ops: ::std::option::Option<TokenBucket>,
    }
    impl ::std::convert::From<&RateLimiter> for RateLimiter {
        fn from(value: &RateLimiter) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for RateLimiter {
        fn default() -> Self {
            Self {
                bandwidth: Default::default(),
                ops: Default::default(),
            }
        }
    }
    impl RateLimiter {
        pub fn builder() -> builder::RateLimiter {
            Default::default()
        }
    }
    ///The configuration of the serial device
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "The configuration of the serial device",
    ///  "type": "object",
    ///  "properties": {
    ///    "serial_out_path": {
    ///      "description": "Path to a file or named pipe on the host to which serial output should be written.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct SerialDevice {
        ///Path to a file or named pipe on the host to which serial output should be written.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub serial_out_path: ::std::option::Option<::std::string::String>,
    }
    impl ::std::convert::From<&SerialDevice> for SerialDevice {
        fn from(value: &SerialDevice) -> Self {
            value.clone()
        }
    }
    impl ::std::default::Default for SerialDevice {
        fn default() -> Self {
            Self {
                serial_out_path: Default::default(),
            }
        }
    }
    impl SerialDevice {
        pub fn builder() -> builder::SerialDevice {
            Default::default()
        }
    }
    ///`SnapshotCreateParams`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "object",
    ///  "required": [
    ///    "mem_file_path",
    ///    "snapshot_path"
    ///  ],
    ///  "properties": {
    ///    "mem_file_path": {
    ///      "description": "Path to the file that will contain the guest memory.",
    ///      "type": "string"
    ///    },
    ///    "snapshot_path": {
    ///      "description": "Path to the file that will contain the microVM state.",
    ///      "type": "string"
    ///    },
    ///    "snapshot_type": {
    ///      "description": "Type of snapshot to create. It is optional and by default, a full snapshot is created.",
    ///      "type": "string",
    ///      "enum": [
    ///        "Full",
    ///        "Diff"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct SnapshotCreateParams {
        ///Path to the file that will contain the guest memory.
        pub mem_file_path: ::std::string::String,
        ///Path to the file that will contain the microVM state.
        pub snapshot_path: ::std::string::String,
        ///Type of snapshot to create. It is optional and by default, a full snapshot is created.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub snapshot_type: ::std::option::Option<SnapshotCreateParamsSnapshotType>,
    }
    impl ::std::convert::From<&SnapshotCreateParams> for SnapshotCreateParams {
        fn from(value: &SnapshotCreateParams) -> Self {
            value.clone()
        }
    }
    impl SnapshotCreateParams {
        pub fn builder() -> builder::SnapshotCreateParams {
            Default::default()
        }
    }
    ///Type of snapshot to create. It is optional and by default, a full snapshot is created.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Type of snapshot to create. It is optional and by default, a full snapshot is created.",
    ///  "type": "string",
    ///  "enum": [
    ///    "Full",
    ///    "Diff"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum SnapshotCreateParamsSnapshotType {
        Full,
        Diff,
    }
    impl ::std::convert::From<&Self> for SnapshotCreateParamsSnapshotType {
        fn from(value: &SnapshotCreateParamsSnapshotType) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for SnapshotCreateParamsSnapshotType {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Full => f.write_str("Full"),
                Self::Diff => f.write_str("Diff"),
            }
        }
    }
    impl ::std::str::FromStr for SnapshotCreateParamsSnapshotType {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Full" => Ok(Self::Full),
                "Diff" => Ok(Self::Diff),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for SnapshotCreateParamsSnapshotType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String>
    for SnapshotCreateParamsSnapshotType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String>
    for SnapshotCreateParamsSnapshotType {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///Defines the configuration used for handling snapshot resume. Exactly one of the two `mem_*` fields must be present in the body of the request.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines the configuration used for handling snapshot resume. Exactly one of the two `mem_*` fields must be present in the body of the request.",
    ///  "type": "object",
    ///  "required": [
    ///    "snapshot_path"
    ///  ],
    ///  "properties": {
    ///    "enable_diff_snapshots": {
    ///      "description": "(Deprecated) Enable dirty page tracking to improve space efficiency of diff snapshots",
    ///      "type": "boolean"
    ///    },
    ///    "mem_backend": {
    ///      "$ref": "#/components/schemas/MemoryBackend"
    ///    },
    ///    "mem_file_path": {
    ///      "description": "Path to the file that contains the guest memory to be loaded. It is only allowed if `mem_backend` is not present. This parameter has been deprecated and it will be removed in future Firecracker release.",
    ///      "type": "string"
    ///    },
    ///    "network_overrides": {
    ///      "description": "Network host device names to override",
    ///      "type": "array",
    ///      "items": {
    ///        "$ref": "#/components/schemas/NetworkOverride"
    ///      }
    ///    },
    ///    "resume_vm": {
    ///      "description": "When set to true, the vm is also resumed if the snapshot load is successful.",
    ///      "type": "boolean"
    ///    },
    ///    "snapshot_path": {
    ///      "description": "Path to the file that contains the microVM state to be loaded.",
    ///      "type": "string"
    ///    },
    ///    "track_dirty_pages": {
    ///      "description": "Enable dirty page tracking to improve space efficiency of diff snapshots",
    ///      "type": "boolean"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct SnapshotLoadParams {
        ///(Deprecated) Enable dirty page tracking to improve space efficiency of diff snapshots
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub enable_diff_snapshots: ::std::option::Option<bool>,
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub mem_backend: ::std::option::Option<MemoryBackend>,
        ///Path to the file that contains the guest memory to be loaded. It is only allowed if `mem_backend` is not present. This parameter has been deprecated and it will be removed in future Firecracker release.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub mem_file_path: ::std::option::Option<::std::string::String>,
        ///Network host device names to override
        #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
        pub network_overrides: ::std::vec::Vec<NetworkOverride>,
        ///When set to true, the vm is also resumed if the snapshot load is successful.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub resume_vm: ::std::option::Option<bool>,
        ///Path to the file that contains the microVM state to be loaded.
        pub snapshot_path: ::std::string::String,
        ///Enable dirty page tracking to improve space efficiency of diff snapshots
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub track_dirty_pages: ::std::option::Option<bool>,
    }
    impl ::std::convert::From<&SnapshotLoadParams> for SnapshotLoadParams {
        fn from(value: &SnapshotLoadParams) -> Self {
            value.clone()
        }
    }
    impl SnapshotLoadParams {
        pub fn builder() -> builder::SnapshotLoadParams {
            Default::default()
        }
    }
    ///Defines a token bucket with a maximum capacity (size), an initial burst size (one_time_burst) and an interval for refilling purposes (refill_time). The refill-rate is derived from size and refill_time, and it is the constant rate at which the tokens replenish. The refill process only starts happening after the initial burst budget is consumed. Consumption from the token bucket is unbounded in speed which allows for bursts bound in size by the amount of tokens available. Once the token bucket is empty, consumption speed is bound by the refill_rate.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines a token bucket with a maximum capacity (size), an initial burst size (one_time_burst) and an interval for refilling purposes (refill_time). The refill-rate is derived from size and refill_time, and it is the constant rate at which the tokens replenish. The refill process only starts happening after the initial burst budget is consumed. Consumption from the token bucket is unbounded in speed which allows for bursts bound in size by the amount of tokens available. Once the token bucket is empty, consumption speed is bound by the refill_rate.",
    ///  "type": "object",
    ///  "required": [
    ///    "refill_time",
    ///    "size"
    ///  ],
    ///  "properties": {
    ///    "one_time_burst": {
    ///      "description": "The initial size of a token bucket.",
    ///      "type": "integer",
    ///      "format": "int64",
    ///      "minimum": 0.0
    ///    },
    ///    "refill_time": {
    ///      "description": "The amount of milliseconds it takes for the bucket to refill.",
    ///      "type": "integer",
    ///      "format": "int64",
    ///      "minimum": 0.0
    ///    },
    ///    "size": {
    ///      "description": "The total number of tokens this bucket can hold.",
    ///      "type": "integer",
    ///      "format": "int64",
    ///      "minimum": 0.0
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct TokenBucket {
        ///The initial size of a token bucket.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub one_time_burst: ::std::option::Option<i64>,
        ///The amount of milliseconds it takes for the bucket to refill.
        pub refill_time: i64,
        ///The total number of tokens this bucket can hold.
        pub size: i64,
    }
    impl ::std::convert::From<&TokenBucket> for TokenBucket {
        fn from(value: &TokenBucket) -> Self {
            value.clone()
        }
    }
    impl TokenBucket {
        pub fn builder() -> builder::TokenBucket {
            Default::default()
        }
    }
    ///vCPU feature modifier (aarch64)
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "vCPU feature modifier (aarch64)",
    ///  "type": "object",
    ///  "required": [
    ///    "bitmap",
    ///    "index"
    ///  ],
    ///  "properties": {
    ///    "bitmap": {
    ///      "description": "32-bit bitmap string defining which bits to modify. Format is \"0b\" followed by 32 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Example \"0b00000000000000000000000001100000\"",
    ///      "type": "string"
    ///    },
    ///    "index": {
    ///      "description": "Index in the kvm_vcpu_init.features array",
    ///      "type": "integer",
    ///      "format": "int32"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct VcpuFeatures {
        ///32-bit bitmap string defining which bits to modify. Format is "0b" followed by 32 characters where '0' = clear bit, '1' = set bit, 'x' = don't modify. Example "0b00000000000000000000000001100000"
        pub bitmap: ::std::string::String,
        ///Index in the kvm_vcpu_init.features array
        pub index: i32,
    }
    impl ::std::convert::From<&VcpuFeatures> for VcpuFeatures {
        fn from(value: &VcpuFeatures) -> Self {
            value.clone()
        }
    }
    impl VcpuFeatures {
        pub fn builder() -> builder::VcpuFeatures {
            Default::default()
        }
    }
    ///Defines the microVM running state. It is especially useful in the snapshotting context.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines the microVM running state. It is especially useful in the snapshotting context.",
    ///  "type": "object",
    ///  "required": [
    ///    "state"
    ///  ],
    ///  "properties": {
    ///    "state": {
    ///      "type": "string",
    ///      "enum": [
    ///        "Paused",
    ///        "Resumed"
    ///      ]
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Vm {
        pub state: VmState,
    }
    impl ::std::convert::From<&Vm> for Vm {
        fn from(value: &Vm) -> Self {
            value.clone()
        }
    }
    impl Vm {
        pub fn builder() -> builder::Vm {
            Default::default()
        }
    }
    ///`VmState`
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "type": "string",
    ///  "enum": [
    ///    "Paused",
    ///    "Resumed"
    ///  ]
    ///}
    /// ```
    /// </details>
    #[derive(
        ::serde::Deserialize,
        ::serde::Serialize,
        Clone,
        Copy,
        Debug,
        Eq,
        Hash,
        Ord,
        PartialEq,
        PartialOrd
    )]
    pub enum VmState {
        Paused,
        Resumed,
    }
    impl ::std::convert::From<&Self> for VmState {
        fn from(value: &VmState) -> Self {
            value.clone()
        }
    }
    impl ::std::fmt::Display for VmState {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
            match *self {
                Self::Paused => f.write_str("Paused"),
                Self::Resumed => f.write_str("Resumed"),
            }
        }
    }
    impl ::std::str::FromStr for VmState {
        type Err = self::error::ConversionError;
        fn from_str(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            match value {
                "Paused" => Ok(Self::Paused),
                "Resumed" => Ok(Self::Resumed),
                _ => Err("invalid value".into()),
            }
        }
    }
    impl ::std::convert::TryFrom<&str> for VmState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &str,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<&::std::string::String> for VmState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: &::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    impl ::std::convert::TryFrom<::std::string::String> for VmState {
        type Error = self::error::ConversionError;
        fn try_from(
            value: ::std::string::String,
        ) -> ::std::result::Result<Self, self::error::ConversionError> {
            value.parse()
        }
    }
    ///Defines a vsock device, backed by a set of Unix Domain Sockets, on the host side. For host-initiated connections, Firecracker will be listening on the Unix socket identified by the path `uds_path`. Firecracker will create this socket, bind and listen on it. Host-initiated connections will be performed by connection to this socket and issuing a connection forwarding request to the desired guest-side vsock port (i.e. `CONNECT 52\n`, to connect to port 52). For guest-initiated connections, Firecracker will expect host software to be bound and listening on Unix sockets at `uds_path_<PORT>`. E.g. "/path/to/host_vsock.sock_52" for port number 52.
    ///
    /// <details><summary>JSON schema</summary>
    ///
    /// ```json
    ///{
    ///  "description": "Defines a vsock device, backed by a set of Unix Domain Sockets, on the host side. For host-initiated connections, Firecracker will be listening on the Unix socket identified by the path `uds_path`. Firecracker will create this socket, bind and listen on it. Host-initiated connections will be performed by connection to this socket and issuing a connection forwarding request to the desired guest-side vsock port (i.e. `CONNECT 52\\n`, to connect to port 52). For guest-initiated connections, Firecracker will expect host software to be bound and listening on Unix sockets at `uds_path_<PORT>`. E.g. \"/path/to/host_vsock.sock_52\" for port number 52.",
    ///  "type": "object",
    ///  "required": [
    ///    "guest_cid",
    ///    "uds_path"
    ///  ],
    ///  "properties": {
    ///    "guest_cid": {
    ///      "description": "Guest Vsock CID",
    ///      "type": "integer",
    ///      "minimum": 3.0
    ///    },
    ///    "uds_path": {
    ///      "description": "Path to UNIX domain socket, used to proxy vsock connections.",
    ///      "type": "string"
    ///    },
    ///    "vsock_id": {
    ///      "description": "This parameter has been deprecated and it will be removed in future Firecracker release.",
    ///      "type": "string"
    ///    }
    ///  }
    ///}
    /// ```
    /// </details>
    #[derive(::serde::Deserialize, ::serde::Serialize, Clone, Debug)]
    pub struct Vsock {
        ///Guest Vsock CID
        pub guest_cid: i64,
        ///Path to UNIX domain socket, used to proxy vsock connections.
        pub uds_path: ::std::string::String,
        ///This parameter has been deprecated and it will be removed in future Firecracker release.
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub vsock_id: ::std::option::Option<::std::string::String>,
    }
    impl ::std::convert::From<&Vsock> for Vsock {
        fn from(value: &Vsock) -> Self {
            value.clone()
        }
    }
    impl Vsock {
        pub fn builder() -> builder::Vsock {
            Default::default()
        }
    }
    /// Types for composing complex structures.
    pub mod builder {
        #[derive(Clone, Debug)]
        pub struct ArmRegisterModifier {
            addr: ::std::result::Result<::std::string::String, ::std::string::String>,
            bitmap: ::std::result::Result<::std::string::String, ::std::string::String>,
        }
        impl ::std::default::Default for ArmRegisterModifier {
            fn default() -> Self {
                Self {
                    addr: Err("no value supplied for addr".to_string()),
                    bitmap: Err("no value supplied for bitmap".to_string()),
                }
            }
        }
        impl ArmRegisterModifier {
            pub fn addr<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.addr = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for addr: {}", e)
                    });
                self
            }
            pub fn bitmap<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.bitmap = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for bitmap: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<ArmRegisterModifier>
        for super::ArmRegisterModifier {
            type Error = super::error::ConversionError;
            fn try_from(
                value: ArmRegisterModifier,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    addr: value.addr?,
                    bitmap: value.bitmap?,
                })
            }
        }
        impl ::std::convert::From<super::ArmRegisterModifier> for ArmRegisterModifier {
            fn from(value: super::ArmRegisterModifier) -> Self {
                Self {
                    addr: Ok(value.addr),
                    bitmap: Ok(value.bitmap),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Balloon {
            amount_mib: ::std::result::Result<i64, ::std::string::String>,
            deflate_on_oom: ::std::result::Result<bool, ::std::string::String>,
            free_page_hinting: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            free_page_reporting: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            stats_polling_interval_s: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Balloon {
            fn default() -> Self {
                Self {
                    amount_mib: Err("no value supplied for amount_mib".to_string()),
                    deflate_on_oom: Err(
                        "no value supplied for deflate_on_oom".to_string(),
                    ),
                    free_page_hinting: Ok(Default::default()),
                    free_page_reporting: Ok(Default::default()),
                    stats_polling_interval_s: Ok(Default::default()),
                }
            }
        }
        impl Balloon {
            pub fn amount_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.amount_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for amount_mib: {}", e)
                    });
                self
            }
            pub fn deflate_on_oom<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.deflate_on_oom = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for deflate_on_oom: {}", e
                        )
                    });
                self
            }
            pub fn free_page_hinting<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.free_page_hinting = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for free_page_hinting: {}",
                            e
                        )
                    });
                self
            }
            pub fn free_page_reporting<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.free_page_reporting = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for free_page_reporting: {}",
                            e
                        )
                    });
                self
            }
            pub fn stats_polling_interval_s<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.stats_polling_interval_s = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for stats_polling_interval_s: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Balloon> for super::Balloon {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Balloon,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    amount_mib: value.amount_mib?,
                    deflate_on_oom: value.deflate_on_oom?,
                    free_page_hinting: value.free_page_hinting?,
                    free_page_reporting: value.free_page_reporting?,
                    stats_polling_interval_s: value.stats_polling_interval_s?,
                })
            }
        }
        impl ::std::convert::From<super::Balloon> for Balloon {
            fn from(value: super::Balloon) -> Self {
                Self {
                    amount_mib: Ok(value.amount_mib),
                    deflate_on_oom: Ok(value.deflate_on_oom),
                    free_page_hinting: Ok(value.free_page_hinting),
                    free_page_reporting: Ok(value.free_page_reporting),
                    stats_polling_interval_s: Ok(value.stats_polling_interval_s),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BalloonHintingStatus {
            guest_cmd: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            host_cmd: ::std::result::Result<i64, ::std::string::String>,
        }
        impl ::std::default::Default for BalloonHintingStatus {
            fn default() -> Self {
                Self {
                    guest_cmd: Ok(Default::default()),
                    host_cmd: Err("no value supplied for host_cmd".to_string()),
                }
            }
        }
        impl BalloonHintingStatus {
            pub fn guest_cmd<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.guest_cmd = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for guest_cmd: {}", e)
                    });
                self
            }
            pub fn host_cmd<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.host_cmd = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for host_cmd: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BalloonHintingStatus>
        for super::BalloonHintingStatus {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BalloonHintingStatus,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    guest_cmd: value.guest_cmd?,
                    host_cmd: value.host_cmd?,
                })
            }
        }
        impl ::std::convert::From<super::BalloonHintingStatus> for BalloonHintingStatus {
            fn from(value: super::BalloonHintingStatus) -> Self {
                Self {
                    guest_cmd: Ok(value.guest_cmd),
                    host_cmd: Ok(value.host_cmd),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BalloonStartCmd {
            acknowledge_on_stop: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for BalloonStartCmd {
            fn default() -> Self {
                Self {
                    acknowledge_on_stop: Ok(Default::default()),
                }
            }
        }
        impl BalloonStartCmd {
            pub fn acknowledge_on_stop<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.acknowledge_on_stop = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for acknowledge_on_stop: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BalloonStartCmd> for super::BalloonStartCmd {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BalloonStartCmd,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    acknowledge_on_stop: value.acknowledge_on_stop?,
                })
            }
        }
        impl ::std::convert::From<super::BalloonStartCmd> for BalloonStartCmd {
            fn from(value: super::BalloonStartCmd) -> Self {
                Self {
                    acknowledge_on_stop: Ok(value.acknowledge_on_stop),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BalloonStats {
            actual_mib: ::std::result::Result<i64, ::std::string::String>,
            actual_pages: ::std::result::Result<i64, ::std::string::String>,
            alloc_stall: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            async_reclaim: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            async_scan: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            available_memory: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            direct_reclaim: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            direct_scan: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            disk_caches: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            free_memory: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            hugetlb_allocations: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            hugetlb_failures: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            major_faults: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            minor_faults: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            oom_kill: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            swap_in: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            swap_out: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            target_mib: ::std::result::Result<i64, ::std::string::String>,
            target_pages: ::std::result::Result<i64, ::std::string::String>,
            total_memory: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for BalloonStats {
            fn default() -> Self {
                Self {
                    actual_mib: Err("no value supplied for actual_mib".to_string()),
                    actual_pages: Err("no value supplied for actual_pages".to_string()),
                    alloc_stall: Ok(Default::default()),
                    async_reclaim: Ok(Default::default()),
                    async_scan: Ok(Default::default()),
                    available_memory: Ok(Default::default()),
                    direct_reclaim: Ok(Default::default()),
                    direct_scan: Ok(Default::default()),
                    disk_caches: Ok(Default::default()),
                    free_memory: Ok(Default::default()),
                    hugetlb_allocations: Ok(Default::default()),
                    hugetlb_failures: Ok(Default::default()),
                    major_faults: Ok(Default::default()),
                    minor_faults: Ok(Default::default()),
                    oom_kill: Ok(Default::default()),
                    swap_in: Ok(Default::default()),
                    swap_out: Ok(Default::default()),
                    target_mib: Err("no value supplied for target_mib".to_string()),
                    target_pages: Err("no value supplied for target_pages".to_string()),
                    total_memory: Ok(Default::default()),
                }
            }
        }
        impl BalloonStats {
            pub fn actual_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.actual_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for actual_mib: {}", e)
                    });
                self
            }
            pub fn actual_pages<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.actual_pages = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for actual_pages: {}", e
                        )
                    });
                self
            }
            pub fn alloc_stall<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.alloc_stall = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for alloc_stall: {}", e)
                    });
                self
            }
            pub fn async_reclaim<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.async_reclaim = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for async_reclaim: {}", e
                        )
                    });
                self
            }
            pub fn async_scan<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.async_scan = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for async_scan: {}", e)
                    });
                self
            }
            pub fn available_memory<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.available_memory = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for available_memory: {}", e
                        )
                    });
                self
            }
            pub fn direct_reclaim<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.direct_reclaim = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for direct_reclaim: {}", e
                        )
                    });
                self
            }
            pub fn direct_scan<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.direct_scan = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for direct_scan: {}", e)
                    });
                self
            }
            pub fn disk_caches<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.disk_caches = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for disk_caches: {}", e)
                    });
                self
            }
            pub fn free_memory<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.free_memory = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for free_memory: {}", e)
                    });
                self
            }
            pub fn hugetlb_allocations<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.hugetlb_allocations = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for hugetlb_allocations: {}",
                            e
                        )
                    });
                self
            }
            pub fn hugetlb_failures<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.hugetlb_failures = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for hugetlb_failures: {}", e
                        )
                    });
                self
            }
            pub fn major_faults<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.major_faults = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for major_faults: {}", e
                        )
                    });
                self
            }
            pub fn minor_faults<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.minor_faults = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for minor_faults: {}", e
                        )
                    });
                self
            }
            pub fn oom_kill<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.oom_kill = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for oom_kill: {}", e)
                    });
                self
            }
            pub fn swap_in<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.swap_in = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for swap_in: {}", e)
                    });
                self
            }
            pub fn swap_out<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.swap_out = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for swap_out: {}", e)
                    });
                self
            }
            pub fn target_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.target_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for target_mib: {}", e)
                    });
                self
            }
            pub fn target_pages<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.target_pages = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for target_pages: {}", e
                        )
                    });
                self
            }
            pub fn total_memory<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.total_memory = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for total_memory: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BalloonStats> for super::BalloonStats {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BalloonStats,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    actual_mib: value.actual_mib?,
                    actual_pages: value.actual_pages?,
                    alloc_stall: value.alloc_stall?,
                    async_reclaim: value.async_reclaim?,
                    async_scan: value.async_scan?,
                    available_memory: value.available_memory?,
                    direct_reclaim: value.direct_reclaim?,
                    direct_scan: value.direct_scan?,
                    disk_caches: value.disk_caches?,
                    free_memory: value.free_memory?,
                    hugetlb_allocations: value.hugetlb_allocations?,
                    hugetlb_failures: value.hugetlb_failures?,
                    major_faults: value.major_faults?,
                    minor_faults: value.minor_faults?,
                    oom_kill: value.oom_kill?,
                    swap_in: value.swap_in?,
                    swap_out: value.swap_out?,
                    target_mib: value.target_mib?,
                    target_pages: value.target_pages?,
                    total_memory: value.total_memory?,
                })
            }
        }
        impl ::std::convert::From<super::BalloonStats> for BalloonStats {
            fn from(value: super::BalloonStats) -> Self {
                Self {
                    actual_mib: Ok(value.actual_mib),
                    actual_pages: Ok(value.actual_pages),
                    alloc_stall: Ok(value.alloc_stall),
                    async_reclaim: Ok(value.async_reclaim),
                    async_scan: Ok(value.async_scan),
                    available_memory: Ok(value.available_memory),
                    direct_reclaim: Ok(value.direct_reclaim),
                    direct_scan: Ok(value.direct_scan),
                    disk_caches: Ok(value.disk_caches),
                    free_memory: Ok(value.free_memory),
                    hugetlb_allocations: Ok(value.hugetlb_allocations),
                    hugetlb_failures: Ok(value.hugetlb_failures),
                    major_faults: Ok(value.major_faults),
                    minor_faults: Ok(value.minor_faults),
                    oom_kill: Ok(value.oom_kill),
                    swap_in: Ok(value.swap_in),
                    swap_out: Ok(value.swap_out),
                    target_mib: Ok(value.target_mib),
                    target_pages: Ok(value.target_pages),
                    total_memory: Ok(value.total_memory),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BalloonStatsUpdate {
            stats_polling_interval_s: ::std::result::Result<i64, ::std::string::String>,
        }
        impl ::std::default::Default for BalloonStatsUpdate {
            fn default() -> Self {
                Self {
                    stats_polling_interval_s: Err(
                        "no value supplied for stats_polling_interval_s".to_string(),
                    ),
                }
            }
        }
        impl BalloonStatsUpdate {
            pub fn stats_polling_interval_s<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.stats_polling_interval_s = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for stats_polling_interval_s: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BalloonStatsUpdate> for super::BalloonStatsUpdate {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BalloonStatsUpdate,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    stats_polling_interval_s: value.stats_polling_interval_s?,
                })
            }
        }
        impl ::std::convert::From<super::BalloonStatsUpdate> for BalloonStatsUpdate {
            fn from(value: super::BalloonStatsUpdate) -> Self {
                Self {
                    stats_polling_interval_s: Ok(value.stats_polling_interval_s),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BalloonUpdate {
            amount_mib: ::std::result::Result<i64, ::std::string::String>,
        }
        impl ::std::default::Default for BalloonUpdate {
            fn default() -> Self {
                Self {
                    amount_mib: Err("no value supplied for amount_mib".to_string()),
                }
            }
        }
        impl BalloonUpdate {
            pub fn amount_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.amount_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for amount_mib: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BalloonUpdate> for super::BalloonUpdate {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BalloonUpdate,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    amount_mib: value.amount_mib?,
                })
            }
        }
        impl ::std::convert::From<super::BalloonUpdate> for BalloonUpdate {
            fn from(value: super::BalloonUpdate) -> Self {
                Self {
                    amount_mib: Ok(value.amount_mib),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct BootSource {
            boot_args: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            initrd_path: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            kernel_image_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for BootSource {
            fn default() -> Self {
                Self {
                    boot_args: Ok(Default::default()),
                    initrd_path: Ok(Default::default()),
                    kernel_image_path: Err(
                        "no value supplied for kernel_image_path".to_string(),
                    ),
                }
            }
        }
        impl BootSource {
            pub fn boot_args<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.boot_args = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for boot_args: {}", e)
                    });
                self
            }
            pub fn initrd_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.initrd_path = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for initrd_path: {}", e)
                    });
                self
            }
            pub fn kernel_image_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.kernel_image_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for kernel_image_path: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<BootSource> for super::BootSource {
            type Error = super::error::ConversionError;
            fn try_from(
                value: BootSource,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    boot_args: value.boot_args?,
                    initrd_path: value.initrd_path?,
                    kernel_image_path: value.kernel_image_path?,
                })
            }
        }
        impl ::std::convert::From<super::BootSource> for BootSource {
            fn from(value: super::BootSource) -> Self {
                Self {
                    boot_args: Ok(value.boot_args),
                    initrd_path: Ok(value.initrd_path),
                    kernel_image_path: Ok(value.kernel_image_path),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct CpuConfig {
            cpuid_modifiers: ::std::result::Result<
                ::std::vec::Vec<super::CpuidLeafModifier>,
                ::std::string::String,
            >,
            kvm_capabilities: ::std::result::Result<
                ::std::vec::Vec<::std::string::String>,
                ::std::string::String,
            >,
            msr_modifiers: ::std::result::Result<
                ::std::vec::Vec<super::MsrModifier>,
                ::std::string::String,
            >,
            reg_modifiers: ::std::result::Result<
                ::std::vec::Vec<super::ArmRegisterModifier>,
                ::std::string::String,
            >,
            vcpu_features: ::std::result::Result<
                ::std::vec::Vec<super::VcpuFeatures>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for CpuConfig {
            fn default() -> Self {
                Self {
                    cpuid_modifiers: Ok(Default::default()),
                    kvm_capabilities: Ok(Default::default()),
                    msr_modifiers: Ok(Default::default()),
                    reg_modifiers: Ok(Default::default()),
                    vcpu_features: Ok(Default::default()),
                }
            }
        }
        impl CpuConfig {
            pub fn cpuid_modifiers<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::CpuidLeafModifier>>,
                T::Error: ::std::fmt::Display,
            {
                self.cpuid_modifiers = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for cpuid_modifiers: {}", e
                        )
                    });
                self
            }
            pub fn kvm_capabilities<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.kvm_capabilities = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for kvm_capabilities: {}", e
                        )
                    });
                self
            }
            pub fn msr_modifiers<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::MsrModifier>>,
                T::Error: ::std::fmt::Display,
            {
                self.msr_modifiers = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for msr_modifiers: {}", e
                        )
                    });
                self
            }
            pub fn reg_modifiers<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::ArmRegisterModifier>>,
                T::Error: ::std::fmt::Display,
            {
                self.reg_modifiers = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for reg_modifiers: {}", e
                        )
                    });
                self
            }
            pub fn vcpu_features<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::VcpuFeatures>>,
                T::Error: ::std::fmt::Display,
            {
                self.vcpu_features = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for vcpu_features: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<CpuConfig> for super::CpuConfig {
            type Error = super::error::ConversionError;
            fn try_from(
                value: CpuConfig,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    cpuid_modifiers: value.cpuid_modifiers?,
                    kvm_capabilities: value.kvm_capabilities?,
                    msr_modifiers: value.msr_modifiers?,
                    reg_modifiers: value.reg_modifiers?,
                    vcpu_features: value.vcpu_features?,
                })
            }
        }
        impl ::std::convert::From<super::CpuConfig> for CpuConfig {
            fn from(value: super::CpuConfig) -> Self {
                Self {
                    cpuid_modifiers: Ok(value.cpuid_modifiers),
                    kvm_capabilities: Ok(value.kvm_capabilities),
                    msr_modifiers: Ok(value.msr_modifiers),
                    reg_modifiers: Ok(value.reg_modifiers),
                    vcpu_features: Ok(value.vcpu_features),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct CpuidLeafModifier {
            flags: ::std::result::Result<i32, ::std::string::String>,
            leaf: ::std::result::Result<::std::string::String, ::std::string::String>,
            modifiers: ::std::result::Result<
                ::std::vec::Vec<super::CpuidRegisterModifier>,
                ::std::string::String,
            >,
            subleaf: ::std::result::Result<::std::string::String, ::std::string::String>,
        }
        impl ::std::default::Default for CpuidLeafModifier {
            fn default() -> Self {
                Self {
                    flags: Err("no value supplied for flags".to_string()),
                    leaf: Err("no value supplied for leaf".to_string()),
                    modifiers: Err("no value supplied for modifiers".to_string()),
                    subleaf: Err("no value supplied for subleaf".to_string()),
                }
            }
        }
        impl CpuidLeafModifier {
            pub fn flags<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i32>,
                T::Error: ::std::fmt::Display,
            {
                self.flags = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for flags: {}", e)
                    });
                self
            }
            pub fn leaf<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.leaf = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for leaf: {}", e)
                    });
                self
            }
            pub fn modifiers<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<
                    ::std::vec::Vec<super::CpuidRegisterModifier>,
                >,
                T::Error: ::std::fmt::Display,
            {
                self.modifiers = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for modifiers: {}", e)
                    });
                self
            }
            pub fn subleaf<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.subleaf = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for subleaf: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<CpuidLeafModifier> for super::CpuidLeafModifier {
            type Error = super::error::ConversionError;
            fn try_from(
                value: CpuidLeafModifier,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    flags: value.flags?,
                    leaf: value.leaf?,
                    modifiers: value.modifiers?,
                    subleaf: value.subleaf?,
                })
            }
        }
        impl ::std::convert::From<super::CpuidLeafModifier> for CpuidLeafModifier {
            fn from(value: super::CpuidLeafModifier) -> Self {
                Self {
                    flags: Ok(value.flags),
                    leaf: Ok(value.leaf),
                    modifiers: Ok(value.modifiers),
                    subleaf: Ok(value.subleaf),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct CpuidRegisterModifier {
            bitmap: ::std::result::Result<::std::string::String, ::std::string::String>,
            register: ::std::result::Result<
                super::CpuidRegisterModifierRegister,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for CpuidRegisterModifier {
            fn default() -> Self {
                Self {
                    bitmap: Err("no value supplied for bitmap".to_string()),
                    register: Err("no value supplied for register".to_string()),
                }
            }
        }
        impl CpuidRegisterModifier {
            pub fn bitmap<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.bitmap = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for bitmap: {}", e)
                    });
                self
            }
            pub fn register<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::CpuidRegisterModifierRegister>,
                T::Error: ::std::fmt::Display,
            {
                self.register = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for register: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<CpuidRegisterModifier>
        for super::CpuidRegisterModifier {
            type Error = super::error::ConversionError;
            fn try_from(
                value: CpuidRegisterModifier,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    bitmap: value.bitmap?,
                    register: value.register?,
                })
            }
        }
        impl ::std::convert::From<super::CpuidRegisterModifier>
        for CpuidRegisterModifier {
            fn from(value: super::CpuidRegisterModifier) -> Self {
                Self {
                    bitmap: Ok(value.bitmap),
                    register: Ok(value.register),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Drive {
            cache_type: ::std::result::Result<
                super::DriveCacheType,
                ::std::string::String,
            >,
            drive_id: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            io_engine: ::std::result::Result<
                super::DriveIoEngine,
                ::std::string::String,
            >,
            is_read_only: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            is_root_device: ::std::result::Result<bool, ::std::string::String>,
            partuuid: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            path_on_host: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
            socket: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Drive {
            fn default() -> Self {
                Self {
                    cache_type: Ok(super::defaults::drive_cache_type()),
                    drive_id: Err("no value supplied for drive_id".to_string()),
                    io_engine: Ok(super::defaults::drive_io_engine()),
                    is_read_only: Ok(Default::default()),
                    is_root_device: Err(
                        "no value supplied for is_root_device".to_string(),
                    ),
                    partuuid: Ok(Default::default()),
                    path_on_host: Ok(Default::default()),
                    rate_limiter: Ok(Default::default()),
                    socket: Ok(Default::default()),
                }
            }
        }
        impl Drive {
            pub fn cache_type<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::DriveCacheType>,
                T::Error: ::std::fmt::Display,
            {
                self.cache_type = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for cache_type: {}", e)
                    });
                self
            }
            pub fn drive_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.drive_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for drive_id: {}", e)
                    });
                self
            }
            pub fn io_engine<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::DriveIoEngine>,
                T::Error: ::std::fmt::Display,
            {
                self.io_engine = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for io_engine: {}", e)
                    });
                self
            }
            pub fn is_read_only<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.is_read_only = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for is_read_only: {}", e
                        )
                    });
                self
            }
            pub fn is_root_device<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.is_root_device = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for is_root_device: {}", e
                        )
                    });
                self
            }
            pub fn partuuid<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.partuuid = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for partuuid: {}", e)
                    });
                self
            }
            pub fn path_on_host<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.path_on_host = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for path_on_host: {}", e
                        )
                    });
                self
            }
            pub fn rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for rate_limiter: {}", e
                        )
                    });
                self
            }
            pub fn socket<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.socket = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for socket: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Drive> for super::Drive {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Drive,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    cache_type: value.cache_type?,
                    drive_id: value.drive_id?,
                    io_engine: value.io_engine?,
                    is_read_only: value.is_read_only?,
                    is_root_device: value.is_root_device?,
                    partuuid: value.partuuid?,
                    path_on_host: value.path_on_host?,
                    rate_limiter: value.rate_limiter?,
                    socket: value.socket?,
                })
            }
        }
        impl ::std::convert::From<super::Drive> for Drive {
            fn from(value: super::Drive) -> Self {
                Self {
                    cache_type: Ok(value.cache_type),
                    drive_id: Ok(value.drive_id),
                    io_engine: Ok(value.io_engine),
                    is_read_only: Ok(value.is_read_only),
                    is_root_device: Ok(value.is_root_device),
                    partuuid: Ok(value.partuuid),
                    path_on_host: Ok(value.path_on_host),
                    rate_limiter: Ok(value.rate_limiter),
                    socket: Ok(value.socket),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct EntropyDevice {
            rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for EntropyDevice {
            fn default() -> Self {
                Self {
                    rate_limiter: Ok(Default::default()),
                }
            }
        }
        impl EntropyDevice {
            pub fn rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for rate_limiter: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<EntropyDevice> for super::EntropyDevice {
            type Error = super::error::ConversionError;
            fn try_from(
                value: EntropyDevice,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    rate_limiter: value.rate_limiter?,
                })
            }
        }
        impl ::std::convert::From<super::EntropyDevice> for EntropyDevice {
            fn from(value: super::EntropyDevice) -> Self {
                Self {
                    rate_limiter: Ok(value.rate_limiter),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Error {
            fault_message: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Error {
            fn default() -> Self {
                Self {
                    fault_message: Ok(Default::default()),
                }
            }
        }
        impl Error {
            pub fn fault_message<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.fault_message = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for fault_message: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Error> for super::Error {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Error,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    fault_message: value.fault_message?,
                })
            }
        }
        impl ::std::convert::From<super::Error> for Error {
            fn from(value: super::Error) -> Self {
                Self {
                    fault_message: Ok(value.fault_message),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct FirecrackerVersion {
            firecracker_version: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for FirecrackerVersion {
            fn default() -> Self {
                Self {
                    firecracker_version: Err(
                        "no value supplied for firecracker_version".to_string(),
                    ),
                }
            }
        }
        impl FirecrackerVersion {
            pub fn firecracker_version<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.firecracker_version = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for firecracker_version: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<FirecrackerVersion> for super::FirecrackerVersion {
            type Error = super::error::ConversionError;
            fn try_from(
                value: FirecrackerVersion,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    firecracker_version: value.firecracker_version?,
                })
            }
        }
        impl ::std::convert::From<super::FirecrackerVersion> for FirecrackerVersion {
            fn from(value: super::FirecrackerVersion) -> Self {
                Self {
                    firecracker_version: Ok(value.firecracker_version),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct FullVmConfiguration {
            balloon: ::std::result::Result<
                ::std::option::Option<super::Balloon>,
                ::std::string::String,
            >,
            boot_source: ::std::result::Result<
                ::std::option::Option<super::BootSource>,
                ::std::string::String,
            >,
            cpu_config: ::std::result::Result<
                ::std::option::Option<super::CpuConfig>,
                ::std::string::String,
            >,
            drives: ::std::result::Result<
                ::std::vec::Vec<super::Drive>,
                ::std::string::String,
            >,
            entropy: ::std::result::Result<
                ::std::option::Option<super::EntropyDevice>,
                ::std::string::String,
            >,
            logger: ::std::result::Result<
                ::std::option::Option<super::Logger>,
                ::std::string::String,
            >,
            machine_config: ::std::result::Result<
                ::std::option::Option<super::MachineConfiguration>,
                ::std::string::String,
            >,
            memory_hotplug: ::std::result::Result<
                ::std::option::Option<super::MemoryHotplugConfig>,
                ::std::string::String,
            >,
            metrics: ::std::result::Result<
                ::std::option::Option<super::Metrics>,
                ::std::string::String,
            >,
            mmds_config: ::std::result::Result<
                ::std::option::Option<super::MmdsConfig>,
                ::std::string::String,
            >,
            network_interfaces: ::std::result::Result<
                ::std::vec::Vec<super::NetworkInterface>,
                ::std::string::String,
            >,
            pmem: ::std::result::Result<
                ::std::vec::Vec<super::Pmem>,
                ::std::string::String,
            >,
            vsock: ::std::result::Result<
                ::std::option::Option<super::Vsock>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for FullVmConfiguration {
            fn default() -> Self {
                Self {
                    balloon: Ok(Default::default()),
                    boot_source: Ok(Default::default()),
                    cpu_config: Ok(Default::default()),
                    drives: Ok(Default::default()),
                    entropy: Ok(Default::default()),
                    logger: Ok(Default::default()),
                    machine_config: Ok(Default::default()),
                    memory_hotplug: Ok(Default::default()),
                    metrics: Ok(Default::default()),
                    mmds_config: Ok(Default::default()),
                    network_interfaces: Ok(Default::default()),
                    pmem: Ok(Default::default()),
                    vsock: Ok(Default::default()),
                }
            }
        }
        impl FullVmConfiguration {
            pub fn balloon<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::Balloon>>,
                T::Error: ::std::fmt::Display,
            {
                self.balloon = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for balloon: {}", e)
                    });
                self
            }
            pub fn boot_source<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::BootSource>>,
                T::Error: ::std::fmt::Display,
            {
                self.boot_source = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for boot_source: {}", e)
                    });
                self
            }
            pub fn cpu_config<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::CpuConfig>>,
                T::Error: ::std::fmt::Display,
            {
                self.cpu_config = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for cpu_config: {}", e)
                    });
                self
            }
            pub fn drives<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::Drive>>,
                T::Error: ::std::fmt::Display,
            {
                self.drives = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for drives: {}", e)
                    });
                self
            }
            pub fn entropy<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::EntropyDevice>>,
                T::Error: ::std::fmt::Display,
            {
                self.entropy = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for entropy: {}", e)
                    });
                self
            }
            pub fn logger<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::Logger>>,
                T::Error: ::std::fmt::Display,
            {
                self.logger = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for logger: {}", e)
                    });
                self
            }
            pub fn machine_config<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<
                    ::std::option::Option<super::MachineConfiguration>,
                >,
                T::Error: ::std::fmt::Display,
            {
                self.machine_config = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for machine_config: {}", e
                        )
                    });
                self
            }
            pub fn memory_hotplug<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<
                    ::std::option::Option<super::MemoryHotplugConfig>,
                >,
                T::Error: ::std::fmt::Display,
            {
                self.memory_hotplug = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for memory_hotplug: {}", e
                        )
                    });
                self
            }
            pub fn metrics<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::Metrics>>,
                T::Error: ::std::fmt::Display,
            {
                self.metrics = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for metrics: {}", e)
                    });
                self
            }
            pub fn mmds_config<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::MmdsConfig>>,
                T::Error: ::std::fmt::Display,
            {
                self.mmds_config = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for mmds_config: {}", e)
                    });
                self
            }
            pub fn network_interfaces<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::NetworkInterface>>,
                T::Error: ::std::fmt::Display,
            {
                self.network_interfaces = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for network_interfaces: {}",
                            e
                        )
                    });
                self
            }
            pub fn pmem<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::Pmem>>,
                T::Error: ::std::fmt::Display,
            {
                self.pmem = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for pmem: {}", e)
                    });
                self
            }
            pub fn vsock<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::Vsock>>,
                T::Error: ::std::fmt::Display,
            {
                self.vsock = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for vsock: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<FullVmConfiguration>
        for super::FullVmConfiguration {
            type Error = super::error::ConversionError;
            fn try_from(
                value: FullVmConfiguration,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    balloon: value.balloon?,
                    boot_source: value.boot_source?,
                    cpu_config: value.cpu_config?,
                    drives: value.drives?,
                    entropy: value.entropy?,
                    logger: value.logger?,
                    machine_config: value.machine_config?,
                    memory_hotplug: value.memory_hotplug?,
                    metrics: value.metrics?,
                    mmds_config: value.mmds_config?,
                    network_interfaces: value.network_interfaces?,
                    pmem: value.pmem?,
                    vsock: value.vsock?,
                })
            }
        }
        impl ::std::convert::From<super::FullVmConfiguration> for FullVmConfiguration {
            fn from(value: super::FullVmConfiguration) -> Self {
                Self {
                    balloon: Ok(value.balloon),
                    boot_source: Ok(value.boot_source),
                    cpu_config: Ok(value.cpu_config),
                    drives: Ok(value.drives),
                    entropy: Ok(value.entropy),
                    logger: Ok(value.logger),
                    machine_config: Ok(value.machine_config),
                    memory_hotplug: Ok(value.memory_hotplug),
                    metrics: Ok(value.metrics),
                    mmds_config: Ok(value.mmds_config),
                    network_interfaces: Ok(value.network_interfaces),
                    pmem: Ok(value.pmem),
                    vsock: Ok(value.vsock),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct InstanceActionInfo {
            action_type: ::std::result::Result<
                super::InstanceActionInfoActionType,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for InstanceActionInfo {
            fn default() -> Self {
                Self {
                    action_type: Err("no value supplied for action_type".to_string()),
                }
            }
        }
        impl InstanceActionInfo {
            pub fn action_type<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::InstanceActionInfoActionType>,
                T::Error: ::std::fmt::Display,
            {
                self.action_type = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for action_type: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<InstanceActionInfo> for super::InstanceActionInfo {
            type Error = super::error::ConversionError;
            fn try_from(
                value: InstanceActionInfo,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    action_type: value.action_type?,
                })
            }
        }
        impl ::std::convert::From<super::InstanceActionInfo> for InstanceActionInfo {
            fn from(value: super::InstanceActionInfo) -> Self {
                Self {
                    action_type: Ok(value.action_type),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct InstanceInfo {
            app_name: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            id: ::std::result::Result<::std::string::String, ::std::string::String>,
            state: ::std::result::Result<
                super::InstanceInfoState,
                ::std::string::String,
            >,
            vmm_version: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for InstanceInfo {
            fn default() -> Self {
                Self {
                    app_name: Err("no value supplied for app_name".to_string()),
                    id: Err("no value supplied for id".to_string()),
                    state: Err("no value supplied for state".to_string()),
                    vmm_version: Err("no value supplied for vmm_version".to_string()),
                }
            }
        }
        impl InstanceInfo {
            pub fn app_name<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.app_name = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for app_name: {}", e)
                    });
                self
            }
            pub fn id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for id: {}", e)
                    });
                self
            }
            pub fn state<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::InstanceInfoState>,
                T::Error: ::std::fmt::Display,
            {
                self.state = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for state: {}", e)
                    });
                self
            }
            pub fn vmm_version<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.vmm_version = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for vmm_version: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<InstanceInfo> for super::InstanceInfo {
            type Error = super::error::ConversionError;
            fn try_from(
                value: InstanceInfo,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    app_name: value.app_name?,
                    id: value.id?,
                    state: value.state?,
                    vmm_version: value.vmm_version?,
                })
            }
        }
        impl ::std::convert::From<super::InstanceInfo> for InstanceInfo {
            fn from(value: super::InstanceInfo) -> Self {
                Self {
                    app_name: Ok(value.app_name),
                    id: Ok(value.id),
                    state: Ok(value.state),
                    vmm_version: Ok(value.vmm_version),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Logger {
            level: ::std::result::Result<super::LoggerLevel, ::std::string::String>,
            log_path: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            module: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            show_level: ::std::result::Result<bool, ::std::string::String>,
            show_log_origin: ::std::result::Result<bool, ::std::string::String>,
        }
        impl ::std::default::Default for Logger {
            fn default() -> Self {
                Self {
                    level: Ok(super::defaults::logger_level()),
                    log_path: Ok(Default::default()),
                    module: Ok(Default::default()),
                    show_level: Ok(Default::default()),
                    show_log_origin: Ok(Default::default()),
                }
            }
        }
        impl Logger {
            pub fn level<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::LoggerLevel>,
                T::Error: ::std::fmt::Display,
            {
                self.level = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for level: {}", e)
                    });
                self
            }
            pub fn log_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.log_path = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for log_path: {}", e)
                    });
                self
            }
            pub fn module<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.module = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for module: {}", e)
                    });
                self
            }
            pub fn show_level<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.show_level = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for show_level: {}", e)
                    });
                self
            }
            pub fn show_log_origin<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.show_log_origin = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for show_log_origin: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Logger> for super::Logger {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Logger,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    level: value.level?,
                    log_path: value.log_path?,
                    module: value.module?,
                    show_level: value.show_level?,
                    show_log_origin: value.show_log_origin?,
                })
            }
        }
        impl ::std::convert::From<super::Logger> for Logger {
            fn from(value: super::Logger) -> Self {
                Self {
                    level: Ok(value.level),
                    log_path: Ok(value.log_path),
                    module: Ok(value.module),
                    show_level: Ok(value.show_level),
                    show_log_origin: Ok(value.show_log_origin),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MachineConfiguration {
            cpu_template: ::std::result::Result<
                ::std::option::Option<super::CpuTemplate>,
                ::std::string::String,
            >,
            huge_pages: ::std::result::Result<
                ::std::option::Option<super::MachineConfigurationHugePages>,
                ::std::string::String,
            >,
            mem_size_mib: ::std::result::Result<i64, ::std::string::String>,
            smt: ::std::result::Result<bool, ::std::string::String>,
            track_dirty_pages: ::std::result::Result<bool, ::std::string::String>,
            vcpu_count: ::std::result::Result<
                ::std::num::NonZeroU64,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MachineConfiguration {
            fn default() -> Self {
                Self {
                    cpu_template: Ok(Default::default()),
                    huge_pages: Ok(Default::default()),
                    mem_size_mib: Err("no value supplied for mem_size_mib".to_string()),
                    smt: Ok(Default::default()),
                    track_dirty_pages: Ok(Default::default()),
                    vcpu_count: Err("no value supplied for vcpu_count".to_string()),
                }
            }
        }
        impl MachineConfiguration {
            pub fn cpu_template<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::CpuTemplate>>,
                T::Error: ::std::fmt::Display,
            {
                self.cpu_template = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for cpu_template: {}", e
                        )
                    });
                self
            }
            pub fn huge_pages<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<
                    ::std::option::Option<super::MachineConfigurationHugePages>,
                >,
                T::Error: ::std::fmt::Display,
            {
                self.huge_pages = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for huge_pages: {}", e)
                    });
                self
            }
            pub fn mem_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.mem_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for mem_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn smt<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.smt = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for smt: {}", e)
                    });
                self
            }
            pub fn track_dirty_pages<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.track_dirty_pages = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for track_dirty_pages: {}",
                            e
                        )
                    });
                self
            }
            pub fn vcpu_count<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::num::NonZeroU64>,
                T::Error: ::std::fmt::Display,
            {
                self.vcpu_count = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for vcpu_count: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MachineConfiguration>
        for super::MachineConfiguration {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MachineConfiguration,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    cpu_template: value.cpu_template?,
                    huge_pages: value.huge_pages?,
                    mem_size_mib: value.mem_size_mib?,
                    smt: value.smt?,
                    track_dirty_pages: value.track_dirty_pages?,
                    vcpu_count: value.vcpu_count?,
                })
            }
        }
        impl ::std::convert::From<super::MachineConfiguration> for MachineConfiguration {
            fn from(value: super::MachineConfiguration) -> Self {
                Self {
                    cpu_template: Ok(value.cpu_template),
                    huge_pages: Ok(value.huge_pages),
                    mem_size_mib: Ok(value.mem_size_mib),
                    smt: Ok(value.smt),
                    track_dirty_pages: Ok(value.track_dirty_pages),
                    vcpu_count: Ok(value.vcpu_count),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MemoryBackend {
            backend_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            backend_type: ::std::result::Result<
                super::MemoryBackendBackendType,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MemoryBackend {
            fn default() -> Self {
                Self {
                    backend_path: Err("no value supplied for backend_path".to_string()),
                    backend_type: Err("no value supplied for backend_type".to_string()),
                }
            }
        }
        impl MemoryBackend {
            pub fn backend_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.backend_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for backend_path: {}", e
                        )
                    });
                self
            }
            pub fn backend_type<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::MemoryBackendBackendType>,
                T::Error: ::std::fmt::Display,
            {
                self.backend_type = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for backend_type: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MemoryBackend> for super::MemoryBackend {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MemoryBackend,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    backend_path: value.backend_path?,
                    backend_type: value.backend_type?,
                })
            }
        }
        impl ::std::convert::From<super::MemoryBackend> for MemoryBackend {
            fn from(value: super::MemoryBackend) -> Self {
                Self {
                    backend_path: Ok(value.backend_path),
                    backend_type: Ok(value.backend_type),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MemoryHotplugConfig {
            block_size_mib: ::std::result::Result<i64, ::std::string::String>,
            slot_size_mib: ::std::result::Result<i64, ::std::string::String>,
            total_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MemoryHotplugConfig {
            fn default() -> Self {
                Self {
                    block_size_mib: Ok(super::defaults::default_u64::<i64, 2>()),
                    slot_size_mib: Ok(super::defaults::default_u64::<i64, 128>()),
                    total_size_mib: Ok(Default::default()),
                }
            }
        }
        impl MemoryHotplugConfig {
            pub fn block_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.block_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for block_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn slot_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.slot_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for slot_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn total_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.total_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for total_size_mib: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MemoryHotplugConfig>
        for super::MemoryHotplugConfig {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MemoryHotplugConfig,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    block_size_mib: value.block_size_mib?,
                    slot_size_mib: value.slot_size_mib?,
                    total_size_mib: value.total_size_mib?,
                })
            }
        }
        impl ::std::convert::From<super::MemoryHotplugConfig> for MemoryHotplugConfig {
            fn from(value: super::MemoryHotplugConfig) -> Self {
                Self {
                    block_size_mib: Ok(value.block_size_mib),
                    slot_size_mib: Ok(value.slot_size_mib),
                    total_size_mib: Ok(value.total_size_mib),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MemoryHotplugSizeUpdate {
            requested_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MemoryHotplugSizeUpdate {
            fn default() -> Self {
                Self {
                    requested_size_mib: Ok(Default::default()),
                }
            }
        }
        impl MemoryHotplugSizeUpdate {
            pub fn requested_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.requested_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for requested_size_mib: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MemoryHotplugSizeUpdate>
        for super::MemoryHotplugSizeUpdate {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MemoryHotplugSizeUpdate,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    requested_size_mib: value.requested_size_mib?,
                })
            }
        }
        impl ::std::convert::From<super::MemoryHotplugSizeUpdate>
        for MemoryHotplugSizeUpdate {
            fn from(value: super::MemoryHotplugSizeUpdate) -> Self {
                Self {
                    requested_size_mib: Ok(value.requested_size_mib),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MemoryHotplugStatus {
            block_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            plugged_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            requested_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            slot_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            total_size_mib: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MemoryHotplugStatus {
            fn default() -> Self {
                Self {
                    block_size_mib: Ok(Default::default()),
                    plugged_size_mib: Ok(Default::default()),
                    requested_size_mib: Ok(Default::default()),
                    slot_size_mib: Ok(Default::default()),
                    total_size_mib: Ok(Default::default()),
                }
            }
        }
        impl MemoryHotplugStatus {
            pub fn block_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.block_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for block_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn plugged_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.plugged_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for plugged_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn requested_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.requested_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for requested_size_mib: {}",
                            e
                        )
                    });
                self
            }
            pub fn slot_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.slot_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for slot_size_mib: {}", e
                        )
                    });
                self
            }
            pub fn total_size_mib<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.total_size_mib = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for total_size_mib: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MemoryHotplugStatus>
        for super::MemoryHotplugStatus {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MemoryHotplugStatus,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    block_size_mib: value.block_size_mib?,
                    plugged_size_mib: value.plugged_size_mib?,
                    requested_size_mib: value.requested_size_mib?,
                    slot_size_mib: value.slot_size_mib?,
                    total_size_mib: value.total_size_mib?,
                })
            }
        }
        impl ::std::convert::From<super::MemoryHotplugStatus> for MemoryHotplugStatus {
            fn from(value: super::MemoryHotplugStatus) -> Self {
                Self {
                    block_size_mib: Ok(value.block_size_mib),
                    plugged_size_mib: Ok(value.plugged_size_mib),
                    requested_size_mib: Ok(value.requested_size_mib),
                    slot_size_mib: Ok(value.slot_size_mib),
                    total_size_mib: Ok(value.total_size_mib),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Metrics {
            metrics_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Metrics {
            fn default() -> Self {
                Self {
                    metrics_path: Err("no value supplied for metrics_path".to_string()),
                }
            }
        }
        impl Metrics {
            pub fn metrics_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.metrics_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for metrics_path: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Metrics> for super::Metrics {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Metrics,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    metrics_path: value.metrics_path?,
                })
            }
        }
        impl ::std::convert::From<super::Metrics> for Metrics {
            fn from(value: super::Metrics) -> Self {
                Self {
                    metrics_path: Ok(value.metrics_path),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MmdsConfig {
            imds_compat: ::std::result::Result<bool, ::std::string::String>,
            ipv4_address: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            network_interfaces: ::std::result::Result<
                ::std::vec::Vec<::std::string::String>,
                ::std::string::String,
            >,
            version: ::std::result::Result<
                super::MmdsConfigVersion,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for MmdsConfig {
            fn default() -> Self {
                Self {
                    imds_compat: Ok(Default::default()),
                    ipv4_address: Ok(super::defaults::mmds_config_ipv4_address()),
                    network_interfaces: Err(
                        "no value supplied for network_interfaces".to_string(),
                    ),
                    version: Ok(super::defaults::mmds_config_version()),
                }
            }
        }
        impl MmdsConfig {
            pub fn imds_compat<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<bool>,
                T::Error: ::std::fmt::Display,
            {
                self.imds_compat = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for imds_compat: {}", e)
                    });
                self
            }
            pub fn ipv4_address<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.ipv4_address = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for ipv4_address: {}", e
                        )
                    });
                self
            }
            pub fn network_interfaces<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.network_interfaces = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for network_interfaces: {}",
                            e
                        )
                    });
                self
            }
            pub fn version<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::MmdsConfigVersion>,
                T::Error: ::std::fmt::Display,
            {
                self.version = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for version: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MmdsConfig> for super::MmdsConfig {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MmdsConfig,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    imds_compat: value.imds_compat?,
                    ipv4_address: value.ipv4_address?,
                    network_interfaces: value.network_interfaces?,
                    version: value.version?,
                })
            }
        }
        impl ::std::convert::From<super::MmdsConfig> for MmdsConfig {
            fn from(value: super::MmdsConfig) -> Self {
                Self {
                    imds_compat: Ok(value.imds_compat),
                    ipv4_address: Ok(value.ipv4_address),
                    network_interfaces: Ok(value.network_interfaces),
                    version: Ok(value.version),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct MsrModifier {
            addr: ::std::result::Result<::std::string::String, ::std::string::String>,
            bitmap: ::std::result::Result<::std::string::String, ::std::string::String>,
        }
        impl ::std::default::Default for MsrModifier {
            fn default() -> Self {
                Self {
                    addr: Err("no value supplied for addr".to_string()),
                    bitmap: Err("no value supplied for bitmap".to_string()),
                }
            }
        }
        impl MsrModifier {
            pub fn addr<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.addr = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for addr: {}", e)
                    });
                self
            }
            pub fn bitmap<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.bitmap = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for bitmap: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<MsrModifier> for super::MsrModifier {
            type Error = super::error::ConversionError;
            fn try_from(
                value: MsrModifier,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    addr: value.addr?,
                    bitmap: value.bitmap?,
                })
            }
        }
        impl ::std::convert::From<super::MsrModifier> for MsrModifier {
            fn from(value: super::MsrModifier) -> Self {
                Self {
                    addr: Ok(value.addr),
                    bitmap: Ok(value.bitmap),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct NetworkInterface {
            guest_mac: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            host_dev_name: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            iface_id: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            rx_rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
            tx_rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for NetworkInterface {
            fn default() -> Self {
                Self {
                    guest_mac: Ok(Default::default()),
                    host_dev_name: Err(
                        "no value supplied for host_dev_name".to_string(),
                    ),
                    iface_id: Err("no value supplied for iface_id".to_string()),
                    rx_rate_limiter: Ok(Default::default()),
                    tx_rate_limiter: Ok(Default::default()),
                }
            }
        }
        impl NetworkInterface {
            pub fn guest_mac<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.guest_mac = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for guest_mac: {}", e)
                    });
                self
            }
            pub fn host_dev_name<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.host_dev_name = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for host_dev_name: {}", e
                        )
                    });
                self
            }
            pub fn iface_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.iface_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for iface_id: {}", e)
                    });
                self
            }
            pub fn rx_rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.rx_rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for rx_rate_limiter: {}", e
                        )
                    });
                self
            }
            pub fn tx_rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.tx_rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for tx_rate_limiter: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<NetworkInterface> for super::NetworkInterface {
            type Error = super::error::ConversionError;
            fn try_from(
                value: NetworkInterface,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    guest_mac: value.guest_mac?,
                    host_dev_name: value.host_dev_name?,
                    iface_id: value.iface_id?,
                    rx_rate_limiter: value.rx_rate_limiter?,
                    tx_rate_limiter: value.tx_rate_limiter?,
                })
            }
        }
        impl ::std::convert::From<super::NetworkInterface> for NetworkInterface {
            fn from(value: super::NetworkInterface) -> Self {
                Self {
                    guest_mac: Ok(value.guest_mac),
                    host_dev_name: Ok(value.host_dev_name),
                    iface_id: Ok(value.iface_id),
                    rx_rate_limiter: Ok(value.rx_rate_limiter),
                    tx_rate_limiter: Ok(value.tx_rate_limiter),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct NetworkOverride {
            host_dev_name: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            iface_id: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for NetworkOverride {
            fn default() -> Self {
                Self {
                    host_dev_name: Err(
                        "no value supplied for host_dev_name".to_string(),
                    ),
                    iface_id: Err("no value supplied for iface_id".to_string()),
                }
            }
        }
        impl NetworkOverride {
            pub fn host_dev_name<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.host_dev_name = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for host_dev_name: {}", e
                        )
                    });
                self
            }
            pub fn iface_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.iface_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for iface_id: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<NetworkOverride> for super::NetworkOverride {
            type Error = super::error::ConversionError;
            fn try_from(
                value: NetworkOverride,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    host_dev_name: value.host_dev_name?,
                    iface_id: value.iface_id?,
                })
            }
        }
        impl ::std::convert::From<super::NetworkOverride> for NetworkOverride {
            fn from(value: super::NetworkOverride) -> Self {
                Self {
                    host_dev_name: Ok(value.host_dev_name),
                    iface_id: Ok(value.iface_id),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct PartialDrive {
            drive_id: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            path_on_host: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for PartialDrive {
            fn default() -> Self {
                Self {
                    drive_id: Err("no value supplied for drive_id".to_string()),
                    path_on_host: Ok(Default::default()),
                    rate_limiter: Ok(Default::default()),
                }
            }
        }
        impl PartialDrive {
            pub fn drive_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.drive_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for drive_id: {}", e)
                    });
                self
            }
            pub fn path_on_host<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.path_on_host = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for path_on_host: {}", e
                        )
                    });
                self
            }
            pub fn rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for rate_limiter: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<PartialDrive> for super::PartialDrive {
            type Error = super::error::ConversionError;
            fn try_from(
                value: PartialDrive,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    drive_id: value.drive_id?,
                    path_on_host: value.path_on_host?,
                    rate_limiter: value.rate_limiter?,
                })
            }
        }
        impl ::std::convert::From<super::PartialDrive> for PartialDrive {
            fn from(value: super::PartialDrive) -> Self {
                Self {
                    drive_id: Ok(value.drive_id),
                    path_on_host: Ok(value.path_on_host),
                    rate_limiter: Ok(value.rate_limiter),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct PartialNetworkInterface {
            iface_id: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            rx_rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
            tx_rate_limiter: ::std::result::Result<
                ::std::option::Option<super::RateLimiter>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for PartialNetworkInterface {
            fn default() -> Self {
                Self {
                    iface_id: Err("no value supplied for iface_id".to_string()),
                    rx_rate_limiter: Ok(Default::default()),
                    tx_rate_limiter: Ok(Default::default()),
                }
            }
        }
        impl PartialNetworkInterface {
            pub fn iface_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.iface_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for iface_id: {}", e)
                    });
                self
            }
            pub fn rx_rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.rx_rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for rx_rate_limiter: {}", e
                        )
                    });
                self
            }
            pub fn tx_rate_limiter<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::RateLimiter>>,
                T::Error: ::std::fmt::Display,
            {
                self.tx_rate_limiter = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for tx_rate_limiter: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<PartialNetworkInterface>
        for super::PartialNetworkInterface {
            type Error = super::error::ConversionError;
            fn try_from(
                value: PartialNetworkInterface,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    iface_id: value.iface_id?,
                    rx_rate_limiter: value.rx_rate_limiter?,
                    tx_rate_limiter: value.tx_rate_limiter?,
                })
            }
        }
        impl ::std::convert::From<super::PartialNetworkInterface>
        for PartialNetworkInterface {
            fn from(value: super::PartialNetworkInterface) -> Self {
                Self {
                    iface_id: Ok(value.iface_id),
                    rx_rate_limiter: Ok(value.rx_rate_limiter),
                    tx_rate_limiter: Ok(value.tx_rate_limiter),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Pmem {
            id: ::std::result::Result<::std::string::String, ::std::string::String>,
            path_on_host: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            read_only: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            root_device: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Pmem {
            fn default() -> Self {
                Self {
                    id: Err("no value supplied for id".to_string()),
                    path_on_host: Err("no value supplied for path_on_host".to_string()),
                    read_only: Ok(Default::default()),
                    root_device: Ok(Default::default()),
                }
            }
        }
        impl Pmem {
            pub fn id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for id: {}", e)
                    });
                self
            }
            pub fn path_on_host<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.path_on_host = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for path_on_host: {}", e
                        )
                    });
                self
            }
            pub fn read_only<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.read_only = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for read_only: {}", e)
                    });
                self
            }
            pub fn root_device<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.root_device = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for root_device: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Pmem> for super::Pmem {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Pmem,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    id: value.id?,
                    path_on_host: value.path_on_host?,
                    read_only: value.read_only?,
                    root_device: value.root_device?,
                })
            }
        }
        impl ::std::convert::From<super::Pmem> for Pmem {
            fn from(value: super::Pmem) -> Self {
                Self {
                    id: Ok(value.id),
                    path_on_host: Ok(value.path_on_host),
                    read_only: Ok(value.read_only),
                    root_device: Ok(value.root_device),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct RateLimiter {
            bandwidth: ::std::result::Result<
                ::std::option::Option<super::TokenBucket>,
                ::std::string::String,
            >,
            ops: ::std::result::Result<
                ::std::option::Option<super::TokenBucket>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for RateLimiter {
            fn default() -> Self {
                Self {
                    bandwidth: Ok(Default::default()),
                    ops: Ok(Default::default()),
                }
            }
        }
        impl RateLimiter {
            pub fn bandwidth<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::TokenBucket>>,
                T::Error: ::std::fmt::Display,
            {
                self.bandwidth = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for bandwidth: {}", e)
                    });
                self
            }
            pub fn ops<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::TokenBucket>>,
                T::Error: ::std::fmt::Display,
            {
                self.ops = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for ops: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<RateLimiter> for super::RateLimiter {
            type Error = super::error::ConversionError;
            fn try_from(
                value: RateLimiter,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    bandwidth: value.bandwidth?,
                    ops: value.ops?,
                })
            }
        }
        impl ::std::convert::From<super::RateLimiter> for RateLimiter {
            fn from(value: super::RateLimiter) -> Self {
                Self {
                    bandwidth: Ok(value.bandwidth),
                    ops: Ok(value.ops),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct SerialDevice {
            serial_out_path: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for SerialDevice {
            fn default() -> Self {
                Self {
                    serial_out_path: Ok(Default::default()),
                }
            }
        }
        impl SerialDevice {
            pub fn serial_out_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.serial_out_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for serial_out_path: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<SerialDevice> for super::SerialDevice {
            type Error = super::error::ConversionError;
            fn try_from(
                value: SerialDevice,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    serial_out_path: value.serial_out_path?,
                })
            }
        }
        impl ::std::convert::From<super::SerialDevice> for SerialDevice {
            fn from(value: super::SerialDevice) -> Self {
                Self {
                    serial_out_path: Ok(value.serial_out_path),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct SnapshotCreateParams {
            mem_file_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            snapshot_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            snapshot_type: ::std::result::Result<
                ::std::option::Option<super::SnapshotCreateParamsSnapshotType>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for SnapshotCreateParams {
            fn default() -> Self {
                Self {
                    mem_file_path: Err(
                        "no value supplied for mem_file_path".to_string(),
                    ),
                    snapshot_path: Err(
                        "no value supplied for snapshot_path".to_string(),
                    ),
                    snapshot_type: Ok(Default::default()),
                }
            }
        }
        impl SnapshotCreateParams {
            pub fn mem_file_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.mem_file_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for mem_file_path: {}", e
                        )
                    });
                self
            }
            pub fn snapshot_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.snapshot_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for snapshot_path: {}", e
                        )
                    });
                self
            }
            pub fn snapshot_type<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<
                    ::std::option::Option<super::SnapshotCreateParamsSnapshotType>,
                >,
                T::Error: ::std::fmt::Display,
            {
                self.snapshot_type = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for snapshot_type: {}", e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<SnapshotCreateParams>
        for super::SnapshotCreateParams {
            type Error = super::error::ConversionError;
            fn try_from(
                value: SnapshotCreateParams,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    mem_file_path: value.mem_file_path?,
                    snapshot_path: value.snapshot_path?,
                    snapshot_type: value.snapshot_type?,
                })
            }
        }
        impl ::std::convert::From<super::SnapshotCreateParams> for SnapshotCreateParams {
            fn from(value: super::SnapshotCreateParams) -> Self {
                Self {
                    mem_file_path: Ok(value.mem_file_path),
                    snapshot_path: Ok(value.snapshot_path),
                    snapshot_type: Ok(value.snapshot_type),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct SnapshotLoadParams {
            enable_diff_snapshots: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            mem_backend: ::std::result::Result<
                ::std::option::Option<super::MemoryBackend>,
                ::std::string::String,
            >,
            mem_file_path: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
            network_overrides: ::std::result::Result<
                ::std::vec::Vec<super::NetworkOverride>,
                ::std::string::String,
            >,
            resume_vm: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
            snapshot_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            track_dirty_pages: ::std::result::Result<
                ::std::option::Option<bool>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for SnapshotLoadParams {
            fn default() -> Self {
                Self {
                    enable_diff_snapshots: Ok(Default::default()),
                    mem_backend: Ok(Default::default()),
                    mem_file_path: Ok(Default::default()),
                    network_overrides: Ok(Default::default()),
                    resume_vm: Ok(Default::default()),
                    snapshot_path: Err(
                        "no value supplied for snapshot_path".to_string(),
                    ),
                    track_dirty_pages: Ok(Default::default()),
                }
            }
        }
        impl SnapshotLoadParams {
            pub fn enable_diff_snapshots<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.enable_diff_snapshots = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for enable_diff_snapshots: {}",
                            e
                        )
                    });
                self
            }
            pub fn mem_backend<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<super::MemoryBackend>>,
                T::Error: ::std::fmt::Display,
            {
                self.mem_backend = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for mem_backend: {}", e)
                    });
                self
            }
            pub fn mem_file_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.mem_file_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for mem_file_path: {}", e
                        )
                    });
                self
            }
            pub fn network_overrides<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::vec::Vec<super::NetworkOverride>>,
                T::Error: ::std::fmt::Display,
            {
                self.network_overrides = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for network_overrides: {}",
                            e
                        )
                    });
                self
            }
            pub fn resume_vm<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.resume_vm = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for resume_vm: {}", e)
                    });
                self
            }
            pub fn snapshot_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.snapshot_path = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for snapshot_path: {}", e
                        )
                    });
                self
            }
            pub fn track_dirty_pages<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<bool>>,
                T::Error: ::std::fmt::Display,
            {
                self.track_dirty_pages = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for track_dirty_pages: {}",
                            e
                        )
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<SnapshotLoadParams> for super::SnapshotLoadParams {
            type Error = super::error::ConversionError;
            fn try_from(
                value: SnapshotLoadParams,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    enable_diff_snapshots: value.enable_diff_snapshots?,
                    mem_backend: value.mem_backend?,
                    mem_file_path: value.mem_file_path?,
                    network_overrides: value.network_overrides?,
                    resume_vm: value.resume_vm?,
                    snapshot_path: value.snapshot_path?,
                    track_dirty_pages: value.track_dirty_pages?,
                })
            }
        }
        impl ::std::convert::From<super::SnapshotLoadParams> for SnapshotLoadParams {
            fn from(value: super::SnapshotLoadParams) -> Self {
                Self {
                    enable_diff_snapshots: Ok(value.enable_diff_snapshots),
                    mem_backend: Ok(value.mem_backend),
                    mem_file_path: Ok(value.mem_file_path),
                    network_overrides: Ok(value.network_overrides),
                    resume_vm: Ok(value.resume_vm),
                    snapshot_path: Ok(value.snapshot_path),
                    track_dirty_pages: Ok(value.track_dirty_pages),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct TokenBucket {
            one_time_burst: ::std::result::Result<
                ::std::option::Option<i64>,
                ::std::string::String,
            >,
            refill_time: ::std::result::Result<i64, ::std::string::String>,
            size: ::std::result::Result<i64, ::std::string::String>,
        }
        impl ::std::default::Default for TokenBucket {
            fn default() -> Self {
                Self {
                    one_time_burst: Ok(Default::default()),
                    refill_time: Err("no value supplied for refill_time".to_string()),
                    size: Err("no value supplied for size".to_string()),
                }
            }
        }
        impl TokenBucket {
            pub fn one_time_burst<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<i64>>,
                T::Error: ::std::fmt::Display,
            {
                self.one_time_burst = value
                    .try_into()
                    .map_err(|e| {
                        format!(
                            "error converting supplied value for one_time_burst: {}", e
                        )
                    });
                self
            }
            pub fn refill_time<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.refill_time = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for refill_time: {}", e)
                    });
                self
            }
            pub fn size<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.size = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for size: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<TokenBucket> for super::TokenBucket {
            type Error = super::error::ConversionError;
            fn try_from(
                value: TokenBucket,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    one_time_burst: value.one_time_burst?,
                    refill_time: value.refill_time?,
                    size: value.size?,
                })
            }
        }
        impl ::std::convert::From<super::TokenBucket> for TokenBucket {
            fn from(value: super::TokenBucket) -> Self {
                Self {
                    one_time_burst: Ok(value.one_time_burst),
                    refill_time: Ok(value.refill_time),
                    size: Ok(value.size),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct VcpuFeatures {
            bitmap: ::std::result::Result<::std::string::String, ::std::string::String>,
            index: ::std::result::Result<i32, ::std::string::String>,
        }
        impl ::std::default::Default for VcpuFeatures {
            fn default() -> Self {
                Self {
                    bitmap: Err("no value supplied for bitmap".to_string()),
                    index: Err("no value supplied for index".to_string()),
                }
            }
        }
        impl VcpuFeatures {
            pub fn bitmap<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.bitmap = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for bitmap: {}", e)
                    });
                self
            }
            pub fn index<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i32>,
                T::Error: ::std::fmt::Display,
            {
                self.index = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for index: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<VcpuFeatures> for super::VcpuFeatures {
            type Error = super::error::ConversionError;
            fn try_from(
                value: VcpuFeatures,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    bitmap: value.bitmap?,
                    index: value.index?,
                })
            }
        }
        impl ::std::convert::From<super::VcpuFeatures> for VcpuFeatures {
            fn from(value: super::VcpuFeatures) -> Self {
                Self {
                    bitmap: Ok(value.bitmap),
                    index: Ok(value.index),
                }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Vm {
            state: ::std::result::Result<super::VmState, ::std::string::String>,
        }
        impl ::std::default::Default for Vm {
            fn default() -> Self {
                Self {
                    state: Err("no value supplied for state".to_string()),
                }
            }
        }
        impl Vm {
            pub fn state<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<super::VmState>,
                T::Error: ::std::fmt::Display,
            {
                self.state = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for state: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Vm> for super::Vm {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Vm,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self { state: value.state? })
            }
        }
        impl ::std::convert::From<super::Vm> for Vm {
            fn from(value: super::Vm) -> Self {
                Self { state: Ok(value.state) }
            }
        }
        #[derive(Clone, Debug)]
        pub struct Vsock {
            guest_cid: ::std::result::Result<i64, ::std::string::String>,
            uds_path: ::std::result::Result<
                ::std::string::String,
                ::std::string::String,
            >,
            vsock_id: ::std::result::Result<
                ::std::option::Option<::std::string::String>,
                ::std::string::String,
            >,
        }
        impl ::std::default::Default for Vsock {
            fn default() -> Self {
                Self {
                    guest_cid: Err("no value supplied for guest_cid".to_string()),
                    uds_path: Err("no value supplied for uds_path".to_string()),
                    vsock_id: Ok(Default::default()),
                }
            }
        }
        impl Vsock {
            pub fn guest_cid<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<i64>,
                T::Error: ::std::fmt::Display,
            {
                self.guest_cid = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for guest_cid: {}", e)
                    });
                self
            }
            pub fn uds_path<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::string::String>,
                T::Error: ::std::fmt::Display,
            {
                self.uds_path = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for uds_path: {}", e)
                    });
                self
            }
            pub fn vsock_id<T>(mut self, value: T) -> Self
            where
                T: ::std::convert::TryInto<::std::option::Option<::std::string::String>>,
                T::Error: ::std::fmt::Display,
            {
                self.vsock_id = value
                    .try_into()
                    .map_err(|e| {
                        format!("error converting supplied value for vsock_id: {}", e)
                    });
                self
            }
        }
        impl ::std::convert::TryFrom<Vsock> for super::Vsock {
            type Error = super::error::ConversionError;
            fn try_from(
                value: Vsock,
            ) -> ::std::result::Result<Self, super::error::ConversionError> {
                Ok(Self {
                    guest_cid: value.guest_cid?,
                    uds_path: value.uds_path?,
                    vsock_id: value.vsock_id?,
                })
            }
        }
        impl ::std::convert::From<super::Vsock> for Vsock {
            fn from(value: super::Vsock) -> Self {
                Self {
                    guest_cid: Ok(value.guest_cid),
                    uds_path: Ok(value.uds_path),
                    vsock_id: Ok(value.vsock_id),
                }
            }
        }
    }
    /// Generation of default values for serde.
    pub mod defaults {
        pub(super) fn default_u64<T, const V: u64>() -> T
        where
            T: ::std::convert::TryFrom<u64>,
            <T as ::std::convert::TryFrom<u64>>::Error: ::std::fmt::Debug,
        {
            T::try_from(V).unwrap()
        }
        pub(super) fn drive_cache_type() -> super::DriveCacheType {
            super::DriveCacheType::Unsafe
        }
        pub(super) fn drive_io_engine() -> super::DriveIoEngine {
            super::DriveIoEngine::Sync
        }
        pub(super) fn logger_level() -> super::LoggerLevel {
            super::LoggerLevel::Info
        }
        pub(super) fn mmds_config_ipv4_address() -> ::std::string::String {
            "169.254.169.254".to_string()
        }
        pub(super) fn mmds_config_version() -> super::MmdsConfigVersion {
            super::MmdsConfigVersion::V1
        }
    }
}
#[derive(Clone, Debug)]
/**Client for Firecracker API

RESTful public-facing API. The API is accessible through HTTP calls on specific URLs carrying JSON modeled data. The transport medium is a Unix Domain Socket.

Version: 1.15.0-dev*/
pub struct Client {
    pub(crate) baseurl: String,
    pub(crate) client: reqwest::Client,
}
impl Client {
    /// Create a new client.
    ///
    /// `baseurl` is the base URL provided to the internal
    /// `reqwest::Client`, and should include a scheme and hostname,
    /// as well as port and a path stem if applicable.
    pub fn new(baseurl: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let client = {
            let dur = ::std::time::Duration::from_secs(15u64);
            reqwest::ClientBuilder::new().connect_timeout(dur).timeout(dur)
        };
        #[cfg(target_arch = "wasm32")]
        let client = reqwest::ClientBuilder::new();
        Self::new_with_client(baseurl, client.build().unwrap())
    }
    /// Construct a new client with an existing `reqwest::Client`,
    /// allowing more control over its configuration.
    ///
    /// `baseurl` is the base URL provided to the internal
    /// `reqwest::Client`, and should include a scheme and hostname,
    /// as well as port and a path stem if applicable.
    pub fn new_with_client(baseurl: &str, client: reqwest::Client) -> Self {
        Self {
            baseurl: baseurl.to_string(),
            client,
        }
    }
}
impl ClientInfo<()> for Client {
    fn api_version() -> &'static str {
        "1.15.0-dev"
    }
    fn baseurl(&self) -> &str {
        self.baseurl.as_str()
    }
    fn client(&self) -> &reqwest::Client {
        &self.client
    }
    fn inner(&self) -> &() {
        &()
    }
}
impl ClientHooks<()> for &Client {}
impl Client {
    /**Returns general information about an instance

Sends a `GET` request to `/`

```ignore
let response = client.describe_instance()
    .send()
    .await;
```*/
    pub fn describe_instance(&self) -> builder::DescribeInstance<'_> {
        builder::DescribeInstance::new(self)
    }
    /**Creates a synchronous action

Sends a `PUT` request to `/actions`

```ignore
let response = client.create_sync_action()
    .body(body)
    .send()
    .await;
```*/
    pub fn create_sync_action(&self) -> builder::CreateSyncAction<'_> {
        builder::CreateSyncAction::new(self)
    }
    /**Returns the current balloon device configuration

Sends a `GET` request to `/balloon`

```ignore
let response = client.describe_balloon_config()
    .send()
    .await;
```*/
    pub fn describe_balloon_config(&self) -> builder::DescribeBalloonConfig<'_> {
        builder::DescribeBalloonConfig::new(self)
    }
    /**Creates or updates a balloon device

Creates a new balloon device if one does not already exist, otherwise updates it, before machine startup. This will fail after machine startup. Will fail if update is not possible.

Sends a `PUT` request to `/balloon`

Arguments:
- `body`: Balloon properties
```ignore
let response = client.put_balloon()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_balloon(&self) -> builder::PutBalloon<'_> {
        builder::PutBalloon::new(self)
    }
    /**Updates a balloon device

Updates an existing balloon device, before or after machine startup. Will fail if update is not possible.

Sends a `PATCH` request to `/balloon`

Arguments:
- `body`: Balloon properties
```ignore
let response = client.patch_balloon()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_balloon(&self) -> builder::PatchBalloon<'_> {
        builder::PatchBalloon::new(self)
    }
    /**Starts a free page hinting run only if enabled pre-boot

Sends a `PATCH` request to `/balloon/hinting/start`

Arguments:
- `body`: When the device completes the hinting whether we should automatically ack this.
```ignore
let response = client.start_balloon_hinting()
    .body(body)
    .send()
    .await;
```*/
    pub fn start_balloon_hinting(&self) -> builder::StartBalloonHinting<'_> {
        builder::StartBalloonHinting::new(self)
    }
    /**Returns the balloon hinting statistics, only if enabled pre-boot

Sends a `GET` request to `/balloon/hinting/status`

```ignore
let response = client.describe_balloon_hinting()
    .send()
    .await;
```*/
    pub fn describe_balloon_hinting(&self) -> builder::DescribeBalloonHinting<'_> {
        builder::DescribeBalloonHinting::new(self)
    }
    /**Stops a free page hinting run only if enabled pre-boot

Sends a `PATCH` request to `/balloon/hinting/stop`

```ignore
let response = client.stop_balloon_hinting()
    .send()
    .await;
```*/
    pub fn stop_balloon_hinting(&self) -> builder::StopBalloonHinting<'_> {
        builder::StopBalloonHinting::new(self)
    }
    /**Returns the latest balloon device statistics, only if enabled pre-boot

Sends a `GET` request to `/balloon/statistics`

```ignore
let response = client.describe_balloon_stats()
    .send()
    .await;
```*/
    pub fn describe_balloon_stats(&self) -> builder::DescribeBalloonStats<'_> {
        builder::DescribeBalloonStats::new(self)
    }
    /**Updates a balloon device statistics polling interval

Updates an existing balloon device statistics interval, before or after machine startup. Will fail if update is not possible.

Sends a `PATCH` request to `/balloon/statistics`

Arguments:
- `body`: Balloon properties
```ignore
let response = client.patch_balloon_stats_interval()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_balloon_stats_interval(
        &self,
    ) -> builder::PatchBalloonStatsInterval<'_> {
        builder::PatchBalloonStatsInterval::new(self)
    }
    /**Creates or updates the boot source. Pre-boot only

Creates new boot source if one does not already exist, otherwise updates it. Will fail if update is not possible.

Sends a `PUT` request to `/boot-source`

Arguments:
- `body`: Guest boot source properties
```ignore
let response = client.put_guest_boot_source()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_guest_boot_source(&self) -> builder::PutGuestBootSource<'_> {
        builder::PutGuestBootSource::new(self)
    }
    /**Configures CPU features flags for the vCPUs of the guest VM. Pre-boot only

Provides configuration to the Firecracker process to specify vCPU resource configuration prior to launching the guest machine.

Sends a `PUT` request to `/cpu-config`

Arguments:
- `body`: CPU configuration request
```ignore
let response = client.put_cpu_configuration()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_cpu_configuration(&self) -> builder::PutCpuConfiguration<'_> {
        builder::PutCpuConfiguration::new(self)
    }
    /**Creates or updates a drive. Pre-boot only

Creates new drive with ID specified by drive_id path parameter. If a drive with the specified ID already exists, updates its state based on new input. Will fail if update is not possible.

Sends a `PUT` request to `/drives/{drive_id}`

Arguments:
- `drive_id`: The id of the guest drive
- `body`: Guest drive properties
```ignore
let response = client.put_guest_drive_by_id()
    .drive_id(drive_id)
    .body(body)
    .send()
    .await;
```*/
    pub fn put_guest_drive_by_id(&self) -> builder::PutGuestDriveById<'_> {
        builder::PutGuestDriveById::new(self)
    }
    /**Updates the properties of a drive. Post-boot only

Updates the properties of the drive with the ID specified by drive_id path parameter. Will fail if update is not possible.

Sends a `PATCH` request to `/drives/{drive_id}`

Arguments:
- `drive_id`: The id of the guest drive
- `body`: Guest drive properties
```ignore
let response = client.patch_guest_drive_by_id()
    .drive_id(drive_id)
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_guest_drive_by_id(&self) -> builder::PatchGuestDriveById<'_> {
        builder::PatchGuestDriveById::new(self)
    }
    /**Creates an entropy device. Pre-boot only

Enables an entropy device that provides high-quality random data to the guest.

Sends a `PUT` request to `/entropy`

Arguments:
- `body`: Guest entropy device properties
```ignore
let response = client.put_entropy_device()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_entropy_device(&self) -> builder::PutEntropyDevice<'_> {
        builder::PutEntropyDevice::new(self)
    }
    /**Retrieves the status of the hotpluggable memory

Reuturn the status of the hotpluggable memory. This can be used to follow the progress of the guest after a PATCH API.

Sends a `GET` request to `/hotplug/memory`

```ignore
let response = client.get_memory_hotplug()
    .send()
    .await;
```*/
    pub fn get_memory_hotplug(&self) -> builder::GetMemoryHotplug<'_> {
        builder::GetMemoryHotplug::new(self)
    }
    /**Configures the hotpluggable memory

Configure the hotpluggable memory, which is a virtio-mem device, with an associated memory area that can be hot(un)plugged in the guest on demand using the PATCH API.

Sends a `PUT` request to `/hotplug/memory`

Arguments:
- `body`: Hotpluggable memory configuration
```ignore
let response = client.put_memory_hotplug()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_memory_hotplug(&self) -> builder::PutMemoryHotplug<'_> {
        builder::PutMemoryHotplug::new(self)
    }
    /**Updates the size of the hotpluggable memory region

Updates the size of the hotpluggable memory region. The guest will plug and unplug memory to hit the requested memory.

Sends a `PATCH` request to `/hotplug/memory`

Arguments:
- `body`: Hotpluggable memory size update
```ignore
let response = client.patch_memory_hotplug()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_memory_hotplug(&self) -> builder::PatchMemoryHotplug<'_> {
        builder::PatchMemoryHotplug::new(self)
    }
    /**Initializes the logger by specifying a named pipe or a file for the logs output

Sends a `PUT` request to `/logger`

Arguments:
- `body`: Logging system description
```ignore
let response = client.put_logger()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_logger(&self) -> builder::PutLogger<'_> {
        builder::PutLogger::new(self)
    }
    /**Gets the machine configuration of the VM

Gets the machine configuration of the VM. When called before the PUT operation, it will return the default values for the vCPU count (=1), memory size (=128 MiB). By default SMT is disabled and there is no CPU Template.

Sends a `GET` request to `/machine-config`

```ignore
let response = client.get_machine_configuration()
    .send()
    .await;
```*/
    pub fn get_machine_configuration(&self) -> builder::GetMachineConfiguration<'_> {
        builder::GetMachineConfiguration::new(self)
    }
    /**Updates the Machine Configuration of the VM. Pre-boot only

Updates the Virtual Machine Configuration with the specified input. Firecracker starts with default values for vCPU count (=1) and memory size (=128 MiB). The vCPU count is restricted to the [1, 32] range. With SMT enabled, the vCPU count is required to be either 1 or an even number in the range. otherwise there are no restrictions regarding the vCPU count. If 2M hugetlbfs pages are specified, then `mem_size_mib` must be a multiple of 2. If any of the parameters has an incorrect value, the whole update fails. All parameters that are optional and are not specified are set to their default values (smt = false, track_dirty_pages = false, cpu_template = None, huge_pages = None).

Sends a `PUT` request to `/machine-config`

Arguments:
- `body`: Machine Configuration Parameters
```ignore
let response = client.put_machine_configuration()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_machine_configuration(&self) -> builder::PutMachineConfiguration<'_> {
        builder::PutMachineConfiguration::new(self)
    }
    /**Partially updates the Machine Configuration of the VM. Pre-boot only

Partially updates the Virtual Machine Configuration with the specified input. If any of the parameters has an incorrect value, the whole update fails.

Sends a `PATCH` request to `/machine-config`

Arguments:
- `body`: A subset of Machine Configuration Parameters
```ignore
let response = client.patch_machine_configuration()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_machine_configuration(&self) -> builder::PatchMachineConfiguration<'_> {
        builder::PatchMachineConfiguration::new(self)
    }
    /**Initializes the metrics system by specifying a named pipe or a file for the metrics output

Sends a `PUT` request to `/metrics`

Arguments:
- `body`: Metrics system description
```ignore
let response = client.put_metrics()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_metrics(&self) -> builder::PutMetrics<'_> {
        builder::PutMetrics::new(self)
    }
    /**Get the MMDS data store

Sends a `GET` request to `/mmds`

```ignore
let response = client.get_mmds()
    .send()
    .await;
```*/
    pub fn get_mmds(&self) -> builder::GetMmds<'_> {
        builder::GetMmds::new(self)
    }
    /**Creates a MMDS (Microvm Metadata Service) data store

Sends a `PUT` request to `/mmds`

Arguments:
- `body`: The MMDS data store as JSON.
```ignore
let response = client.put_mmds()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_mmds(&self) -> builder::PutMmds<'_> {
        builder::PutMmds::new(self)
    }
    /**Updates the MMDS data store

Sends a `PATCH` request to `/mmds`

Arguments:
- `body`: The MMDS data store patch JSON.
```ignore
let response = client.patch_mmds()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_mmds(&self) -> builder::PatchMmds<'_> {
        builder::PatchMmds::new(self)
    }
    /**Set MMDS configuration. Pre-boot only

Configures MMDS version, IPv4 address used by the MMDS network stack and interfaces that allow MMDS requests.

Sends a `PUT` request to `/mmds/config`

Arguments:
- `body`: The MMDS configuration as JSON.
```ignore
let response = client.put_mmds_config()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_mmds_config(&self) -> builder::PutMmdsConfig<'_> {
        builder::PutMmdsConfig::new(self)
    }
    /**Creates a network interface. Pre-boot only

Creates new network interface with ID specified by iface_id path parameter.

Sends a `PUT` request to `/network-interfaces/{iface_id}`

Arguments:
- `iface_id`: The id of the guest network interface
- `body`: Guest network interface properties
```ignore
let response = client.put_guest_network_interface_by_id()
    .iface_id(iface_id)
    .body(body)
    .send()
    .await;
```*/
    pub fn put_guest_network_interface_by_id(
        &self,
    ) -> builder::PutGuestNetworkInterfaceById<'_> {
        builder::PutGuestNetworkInterfaceById::new(self)
    }
    /**Updates the rate limiters applied to a network interface. Post-boot only

Updates the rate limiters applied to a network interface.

Sends a `PATCH` request to `/network-interfaces/{iface_id}`

Arguments:
- `iface_id`: The id of the guest network interface
- `body`: A subset of the guest network interface properties
```ignore
let response = client.patch_guest_network_interface_by_id()
    .iface_id(iface_id)
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_guest_network_interface_by_id(
        &self,
    ) -> builder::PatchGuestNetworkInterfaceById<'_> {
        builder::PatchGuestNetworkInterfaceById::new(self)
    }
    /**Creates or updates a pmem device. Pre-boot only

Creates new pmem device with ID specified by id parameter. If a pmem device with the specified ID already exists, updates its state based on new input. Will fail if update is not possible.

Sends a `PUT` request to `/pmem/{id}`

Arguments:
- `id`: The id of the guest pmem device
- `body`: Guest pmem device properties
```ignore
let response = client.put_guest_pmem_by_id()
    .id(id)
    .body(body)
    .send()
    .await;
```*/
    pub fn put_guest_pmem_by_id(&self) -> builder::PutGuestPmemById<'_> {
        builder::PutGuestPmemById::new(self)
    }
    /**Configures the serial console

Configure the serial console, which the guest can write its kernel logs to. Has no effect if the serial console is not also enabled on the guest kernel command line

Sends a `PUT` request to `/serial`

Arguments:
- `body`: Serial console properties
```ignore
let response = client.put_serial_device()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_serial_device(&self) -> builder::PutSerialDevice<'_> {
        builder::PutSerialDevice::new(self)
    }
    /**Creates a full or diff snapshot. Post-boot only

Creates a snapshot of the microVM state. The microVM should be in the `Paused` state.

Sends a `PUT` request to `/snapshot/create`

Arguments:
- `body`: The configuration used for creating a snapshot.
```ignore
let response = client.create_snapshot()
    .body(body)
    .send()
    .await;
```*/
    pub fn create_snapshot(&self) -> builder::CreateSnapshot<'_> {
        builder::CreateSnapshot::new(self)
    }
    /**Loads a snapshot. Pre-boot only

Loads the microVM state from a snapshot. Only accepted on a fresh Firecracker process (before configuring any resource other than the Logger and Metrics).

Sends a `PUT` request to `/snapshot/load`

Arguments:
- `body`: The configuration used for loading a snapshot.
```ignore
let response = client.load_snapshot()
    .body(body)
    .send()
    .await;
```*/
    pub fn load_snapshot(&self) -> builder::LoadSnapshot<'_> {
        builder::LoadSnapshot::new(self)
    }
    /**Gets the Firecracker version

Sends a `GET` request to `/version`

```ignore
let response = client.get_firecracker_version()
    .send()
    .await;
```*/
    pub fn get_firecracker_version(&self) -> builder::GetFirecrackerVersion<'_> {
        builder::GetFirecrackerVersion::new(self)
    }
    /**Updates the microVM state

Sets the desired state (Paused or Resumed) for the microVM.

Sends a `PATCH` request to `/vm`

Arguments:
- `body`: The microVM state
```ignore
let response = client.patch_vm()
    .body(body)
    .send()
    .await;
```*/
    pub fn patch_vm(&self) -> builder::PatchVm<'_> {
        builder::PatchVm::new(self)
    }
    /**Gets the full VM configuration

Gets configuration for all VM resources. If the VM is restored from a snapshot, the boot-source, machine-config.smt and machine-config.cpu_template will be empty.

Sends a `GET` request to `/vm/config`

```ignore
let response = client.get_export_vm_config()
    .send()
    .await;
```*/
    pub fn get_export_vm_config(&self) -> builder::GetExportVmConfig<'_> {
        builder::GetExportVmConfig::new(self)
    }
    /**Creates/updates a vsock device. Pre-boot only

The first call creates the device with the configuration specified in body. Subsequent calls will update the device configuration. May fail if update is not possible.

Sends a `PUT` request to `/vsock`

Arguments:
- `body`: Guest vsock properties
```ignore
let response = client.put_guest_vsock()
    .body(body)
    .send()
    .await;
```*/
    pub fn put_guest_vsock(&self) -> builder::PutGuestVsock<'_> {
        builder::PutGuestVsock::new(self)
    }
}
/// Types for composing operation parameters.
#[allow(clippy::all)]
pub mod builder {
    use super::types;
    #[allow(unused_imports)]
    use super::{
        encode_path, ByteStream, ClientInfo, ClientHooks, Error, OperationInfo,
        RequestBuilderExt, ResponseValue,
    };
    /**Builder for [`Client::describe_instance`]

[`Client::describe_instance`]: super::Client::describe_instance*/
    #[derive(Debug, Clone)]
    pub struct DescribeInstance<'a> {
        client: &'a super::Client,
    }
    impl<'a> DescribeInstance<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::InstanceInfo>, Error<()>> {
            let Self { client } = self;
            let url = format!("{}/", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "describe_instance",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::create_sync_action`]

[`Client::create_sync_action`]: super::Client::create_sync_action*/
    #[derive(Debug, Clone)]
    pub struct CreateSyncAction<'a> {
        client: &'a super::Client,
        body: Result<types::builder::InstanceActionInfo, String>,
    }
    impl<'a> CreateSyncAction<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::InstanceActionInfo>,
            <V as std::convert::TryInto<
                types::InstanceActionInfo,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `InstanceActionInfo` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::InstanceActionInfo,
            ) -> types::builder::InstanceActionInfo,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/actions`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::InstanceActionInfo::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/actions", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "create_sync_action",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::describe_balloon_config`]

[`Client::describe_balloon_config`]: super::Client::describe_balloon_config*/
    #[derive(Debug, Clone)]
    pub struct DescribeBalloonConfig<'a> {
        client: &'a super::Client,
    }
    impl<'a> DescribeBalloonConfig<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/balloon`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::Balloon>, Error<types::Error>> {
            let Self { client } = self;
            let url = format!("{}/balloon", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "describe_balloon_config",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_balloon`]

[`Client::put_balloon`]: super::Client::put_balloon*/
    #[derive(Debug, Clone)]
    pub struct PutBalloon<'a> {
        client: &'a super::Client,
        body: Result<types::builder::Balloon, String>,
    }
    impl<'a> PutBalloon<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Balloon>,
            <V as std::convert::TryInto<types::Balloon>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Balloon` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Balloon) -> types::builder::Balloon,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/balloon`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::Balloon::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/balloon", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_balloon",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_balloon`]

[`Client::patch_balloon`]: super::Client::patch_balloon*/
    #[derive(Debug, Clone)]
    pub struct PatchBalloon<'a> {
        client: &'a super::Client,
        body: Result<types::builder::BalloonUpdate, String>,
    }
    impl<'a> PatchBalloon<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::BalloonUpdate>,
            <V as std::convert::TryInto<types::BalloonUpdate>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `BalloonUpdate` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::BalloonUpdate,
            ) -> types::builder::BalloonUpdate,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/balloon`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::BalloonUpdate::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/balloon", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_balloon",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::start_balloon_hinting`]

[`Client::start_balloon_hinting`]: super::Client::start_balloon_hinting*/
    #[derive(Debug, Clone)]
    pub struct StartBalloonHinting<'a> {
        client: &'a super::Client,
        body: Result<types::builder::BalloonStartCmd, String>,
    }
    impl<'a> StartBalloonHinting<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::BalloonStartCmd>,
            <V as std::convert::TryInto<
                types::BalloonStartCmd,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `BalloonStartCmd` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::BalloonStartCmd,
            ) -> types::builder::BalloonStartCmd,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/balloon/hinting/start`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::BalloonStartCmd::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/balloon/hinting/start", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "start_balloon_hinting",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::describe_balloon_hinting`]

[`Client::describe_balloon_hinting`]: super::Client::describe_balloon_hinting*/
    #[derive(Debug, Clone)]
    pub struct DescribeBalloonHinting<'a> {
        client: &'a super::Client,
    }
    impl<'a> DescribeBalloonHinting<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/balloon/hinting/status`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::BalloonHintingStatus>, Error<types::Error>> {
            let Self { client } = self;
            let url = format!("{}/balloon/hinting/status", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "describe_balloon_hinting",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::stop_balloon_hinting`]

[`Client::stop_balloon_hinting`]: super::Client::stop_balloon_hinting*/
    #[derive(Debug, Clone)]
    pub struct StopBalloonHinting<'a> {
        client: &'a super::Client,
    }
    impl<'a> StopBalloonHinting<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `PATCH` request to `/balloon/hinting/stop`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client } = self;
            let url = format!("{}/balloon/hinting/stop", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "stop_balloon_hinting",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::describe_balloon_stats`]

[`Client::describe_balloon_stats`]: super::Client::describe_balloon_stats*/
    #[derive(Debug, Clone)]
    pub struct DescribeBalloonStats<'a> {
        client: &'a super::Client,
    }
    impl<'a> DescribeBalloonStats<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/balloon/statistics`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::BalloonStats>, Error<types::Error>> {
            let Self { client } = self;
            let url = format!("{}/balloon/statistics", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "describe_balloon_stats",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_balloon_stats_interval`]

[`Client::patch_balloon_stats_interval`]: super::Client::patch_balloon_stats_interval*/
    #[derive(Debug, Clone)]
    pub struct PatchBalloonStatsInterval<'a> {
        client: &'a super::Client,
        body: Result<types::builder::BalloonStatsUpdate, String>,
    }
    impl<'a> PatchBalloonStatsInterval<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::BalloonStatsUpdate>,
            <V as std::convert::TryInto<
                types::BalloonStatsUpdate,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `BalloonStatsUpdate` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::BalloonStatsUpdate,
            ) -> types::builder::BalloonStatsUpdate,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/balloon/statistics`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::BalloonStatsUpdate::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/balloon/statistics", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_balloon_stats_interval",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_guest_boot_source`]

[`Client::put_guest_boot_source`]: super::Client::put_guest_boot_source*/
    #[derive(Debug, Clone)]
    pub struct PutGuestBootSource<'a> {
        client: &'a super::Client,
        body: Result<types::builder::BootSource, String>,
    }
    impl<'a> PutGuestBootSource<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::BootSource>,
            <V as std::convert::TryInto<types::BootSource>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `BootSource` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::BootSource,
            ) -> types::builder::BootSource,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/boot-source`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::BootSource::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/boot-source", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_guest_boot_source",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_cpu_configuration`]

[`Client::put_cpu_configuration`]: super::Client::put_cpu_configuration*/
    #[derive(Debug, Clone)]
    pub struct PutCpuConfiguration<'a> {
        client: &'a super::Client,
        body: Result<types::builder::CpuConfig, String>,
    }
    impl<'a> PutCpuConfiguration<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::CpuConfig>,
            <V as std::convert::TryInto<types::CpuConfig>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `CpuConfig` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::CpuConfig) -> types::builder::CpuConfig,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/cpu-config`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::CpuConfig::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/cpu-config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_cpu_configuration",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_guest_drive_by_id`]

[`Client::put_guest_drive_by_id`]: super::Client::put_guest_drive_by_id*/
    #[derive(Debug, Clone)]
    pub struct PutGuestDriveById<'a> {
        client: &'a super::Client,
        drive_id: Result<::std::string::String, String>,
        body: Result<types::builder::Drive, String>,
    }
    impl<'a> PutGuestDriveById<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                drive_id: Err("drive_id was not initialized".to_string()),
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn drive_id<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<::std::string::String>,
        {
            self.drive_id = value
                .try_into()
                .map_err(|_| {
                    "conversion to `:: std :: string :: String` for drive_id failed"
                        .to_string()
                });
            self
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Drive>,
            <V as std::convert::TryInto<types::Drive>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Drive` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Drive) -> types::builder::Drive,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/drives/{drive_id}`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, drive_id, body } = self;
            let drive_id = drive_id.map_err(Error::InvalidRequest)?;
            let body = body
                .and_then(|v| types::Drive::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!(
                "{}/drives/{}", client.baseurl, encode_path(& drive_id.to_string()),
            );
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_guest_drive_by_id",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_guest_drive_by_id`]

[`Client::patch_guest_drive_by_id`]: super::Client::patch_guest_drive_by_id*/
    #[derive(Debug, Clone)]
    pub struct PatchGuestDriveById<'a> {
        client: &'a super::Client,
        drive_id: Result<::std::string::String, String>,
        body: Result<types::builder::PartialDrive, String>,
    }
    impl<'a> PatchGuestDriveById<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                drive_id: Err("drive_id was not initialized".to_string()),
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn drive_id<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<::std::string::String>,
        {
            self.drive_id = value
                .try_into()
                .map_err(|_| {
                    "conversion to `:: std :: string :: String` for drive_id failed"
                        .to_string()
                });
            self
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::PartialDrive>,
            <V as std::convert::TryInto<types::PartialDrive>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `PartialDrive` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::PartialDrive,
            ) -> types::builder::PartialDrive,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/drives/{drive_id}`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, drive_id, body } = self;
            let drive_id = drive_id.map_err(Error::InvalidRequest)?;
            let body = body
                .and_then(|v| {
                    types::PartialDrive::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!(
                "{}/drives/{}", client.baseurl, encode_path(& drive_id.to_string()),
            );
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_guest_drive_by_id",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_entropy_device`]

[`Client::put_entropy_device`]: super::Client::put_entropy_device*/
    #[derive(Debug, Clone)]
    pub struct PutEntropyDevice<'a> {
        client: &'a super::Client,
        body: Result<types::builder::EntropyDevice, String>,
    }
    impl<'a> PutEntropyDevice<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::EntropyDevice>,
            <V as std::convert::TryInto<types::EntropyDevice>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `EntropyDevice` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::EntropyDevice,
            ) -> types::builder::EntropyDevice,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/entropy`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<()>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::EntropyDevice::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/entropy", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_entropy_device",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::get_memory_hotplug`]

[`Client::get_memory_hotplug`]: super::Client::get_memory_hotplug*/
    #[derive(Debug, Clone)]
    pub struct GetMemoryHotplug<'a> {
        client: &'a super::Client,
    }
    impl<'a> GetMemoryHotplug<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/hotplug/memory`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::MemoryHotplugStatus>, Error<()>> {
            let Self { client } = self;
            let url = format!("{}/hotplug/memory", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "get_memory_hotplug",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_memory_hotplug`]

[`Client::put_memory_hotplug`]: super::Client::put_memory_hotplug*/
    #[derive(Debug, Clone)]
    pub struct PutMemoryHotplug<'a> {
        client: &'a super::Client,
        body: Result<types::builder::MemoryHotplugConfig, String>,
    }
    impl<'a> PutMemoryHotplug<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MemoryHotplugConfig>,
            <V as std::convert::TryInto<
                types::MemoryHotplugConfig,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `MemoryHotplugConfig` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::MemoryHotplugConfig,
            ) -> types::builder::MemoryHotplugConfig,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/hotplug/memory`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<()>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::MemoryHotplugConfig::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/hotplug/memory", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_memory_hotplug",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_memory_hotplug`]

[`Client::patch_memory_hotplug`]: super::Client::patch_memory_hotplug*/
    #[derive(Debug, Clone)]
    pub struct PatchMemoryHotplug<'a> {
        client: &'a super::Client,
        body: Result<types::builder::MemoryHotplugSizeUpdate, String>,
    }
    impl<'a> PatchMemoryHotplug<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MemoryHotplugSizeUpdate>,
            <V as std::convert::TryInto<
                types::MemoryHotplugSizeUpdate,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!(
                        "conversion to `MemoryHotplugSizeUpdate` for body failed: {}", s
                    )
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::MemoryHotplugSizeUpdate,
            ) -> types::builder::MemoryHotplugSizeUpdate,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/hotplug/memory`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<()>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::MemoryHotplugSizeUpdate::try_from(v)
                        .map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/hotplug/memory", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_memory_hotplug",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_logger`]

[`Client::put_logger`]: super::Client::put_logger*/
    #[derive(Debug, Clone)]
    pub struct PutLogger<'a> {
        client: &'a super::Client,
        body: Result<types::builder::Logger, String>,
    }
    impl<'a> PutLogger<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Logger>,
            <V as std::convert::TryInto<types::Logger>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Logger` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Logger) -> types::builder::Logger,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/logger`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::Logger::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/logger", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_logger",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::get_machine_configuration`]

[`Client::get_machine_configuration`]: super::Client::get_machine_configuration*/
    #[derive(Debug, Clone)]
    pub struct GetMachineConfiguration<'a> {
        client: &'a super::Client,
    }
    impl<'a> GetMachineConfiguration<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/machine-config`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::MachineConfiguration>, Error<()>> {
            let Self { client } = self;
            let url = format!("{}/machine-config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "get_machine_configuration",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_machine_configuration`]

[`Client::put_machine_configuration`]: super::Client::put_machine_configuration*/
    #[derive(Debug, Clone)]
    pub struct PutMachineConfiguration<'a> {
        client: &'a super::Client,
        body: Result<types::builder::MachineConfiguration, String>,
    }
    impl<'a> PutMachineConfiguration<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MachineConfiguration>,
            <V as std::convert::TryInto<
                types::MachineConfiguration,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!(
                        "conversion to `MachineConfiguration` for body failed: {}", s
                    )
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::MachineConfiguration,
            ) -> types::builder::MachineConfiguration,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/machine-config`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::MachineConfiguration::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/machine-config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_machine_configuration",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_machine_configuration`]

[`Client::patch_machine_configuration`]: super::Client::patch_machine_configuration*/
    #[derive(Debug, Clone)]
    pub struct PatchMachineConfiguration<'a> {
        client: &'a super::Client,
        body: Result<types::builder::MachineConfiguration, String>,
    }
    impl<'a> PatchMachineConfiguration<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MachineConfiguration>,
            <V as std::convert::TryInto<
                types::MachineConfiguration,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!(
                        "conversion to `MachineConfiguration` for body failed: {}", s
                    )
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::MachineConfiguration,
            ) -> types::builder::MachineConfiguration,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/machine-config`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::MachineConfiguration::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/machine-config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_machine_configuration",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_metrics`]

[`Client::put_metrics`]: super::Client::put_metrics*/
    #[derive(Debug, Clone)]
    pub struct PutMetrics<'a> {
        client: &'a super::Client,
        body: Result<types::builder::Metrics, String>,
    }
    impl<'a> PutMetrics<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Metrics>,
            <V as std::convert::TryInto<types::Metrics>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Metrics` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Metrics) -> types::builder::Metrics,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/metrics`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::Metrics::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/metrics", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_metrics",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::get_mmds`]

[`Client::get_mmds`]: super::Client::get_mmds*/
    #[derive(Debug, Clone)]
    pub struct GetMmds<'a> {
        client: &'a super::Client,
    }
    impl<'a> GetMmds<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/mmds`
        pub async fn send(
            self,
        ) -> Result<
            ResponseValue<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
            Error<types::Error>,
        > {
            let Self { client } = self;
            let url = format!("{}/mmds", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "get_mmds",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                404u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_mmds`]

[`Client::put_mmds`]: super::Client::put_mmds*/
    #[derive(Debug, Clone)]
    pub struct PutMmds<'a> {
        client: &'a super::Client,
        body: Result<types::MmdsContentsObject, String>,
    }
    impl<'a> PutMmds<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Err("body was not initialized".to_string()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MmdsContentsObject>,
        {
            self.body = value
                .try_into()
                .map_err(|_| {
                    "conversion to `MmdsContentsObject` for body failed".to_string()
                });
            self
        }
        ///Sends a `PUT` request to `/mmds`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body.map_err(Error::InvalidRequest)?;
            let url = format!("{}/mmds", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_mmds",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_mmds`]

[`Client::patch_mmds`]: super::Client::patch_mmds*/
    #[derive(Debug, Clone)]
    pub struct PatchMmds<'a> {
        client: &'a super::Client,
        body: Result<types::MmdsContentsObject, String>,
    }
    impl<'a> PatchMmds<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Err("body was not initialized".to_string()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MmdsContentsObject>,
        {
            self.body = value
                .try_into()
                .map_err(|_| {
                    "conversion to `MmdsContentsObject` for body failed".to_string()
                });
            self
        }
        ///Sends a `PATCH` request to `/mmds`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body.map_err(Error::InvalidRequest)?;
            let url = format!("{}/mmds", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_mmds",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_mmds_config`]

[`Client::put_mmds_config`]: super::Client::put_mmds_config*/
    #[derive(Debug, Clone)]
    pub struct PutMmdsConfig<'a> {
        client: &'a super::Client,
        body: Result<types::builder::MmdsConfig, String>,
    }
    impl<'a> PutMmdsConfig<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::MmdsConfig>,
            <V as std::convert::TryInto<types::MmdsConfig>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `MmdsConfig` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::MmdsConfig,
            ) -> types::builder::MmdsConfig,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/mmds/config`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::MmdsConfig::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/mmds/config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_mmds_config",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_guest_network_interface_by_id`]

[`Client::put_guest_network_interface_by_id`]: super::Client::put_guest_network_interface_by_id*/
    #[derive(Debug, Clone)]
    pub struct PutGuestNetworkInterfaceById<'a> {
        client: &'a super::Client,
        iface_id: Result<::std::string::String, String>,
        body: Result<types::builder::NetworkInterface, String>,
    }
    impl<'a> PutGuestNetworkInterfaceById<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                iface_id: Err("iface_id was not initialized".to_string()),
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn iface_id<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<::std::string::String>,
        {
            self.iface_id = value
                .try_into()
                .map_err(|_| {
                    "conversion to `:: std :: string :: String` for iface_id failed"
                        .to_string()
                });
            self
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::NetworkInterface>,
            <V as std::convert::TryInto<
                types::NetworkInterface,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `NetworkInterface` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::NetworkInterface,
            ) -> types::builder::NetworkInterface,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/network-interfaces/{iface_id}`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, iface_id, body } = self;
            let iface_id = iface_id.map_err(Error::InvalidRequest)?;
            let body = body
                .and_then(|v| {
                    types::NetworkInterface::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!(
                "{}/network-interfaces/{}", client.baseurl, encode_path(& iface_id
                .to_string()),
            );
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_guest_network_interface_by_id",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_guest_network_interface_by_id`]

[`Client::patch_guest_network_interface_by_id`]: super::Client::patch_guest_network_interface_by_id*/
    #[derive(Debug, Clone)]
    pub struct PatchGuestNetworkInterfaceById<'a> {
        client: &'a super::Client,
        iface_id: Result<::std::string::String, String>,
        body: Result<types::builder::PartialNetworkInterface, String>,
    }
    impl<'a> PatchGuestNetworkInterfaceById<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                iface_id: Err("iface_id was not initialized".to_string()),
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn iface_id<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<::std::string::String>,
        {
            self.iface_id = value
                .try_into()
                .map_err(|_| {
                    "conversion to `:: std :: string :: String` for iface_id failed"
                        .to_string()
                });
            self
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::PartialNetworkInterface>,
            <V as std::convert::TryInto<
                types::PartialNetworkInterface,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!(
                        "conversion to `PartialNetworkInterface` for body failed: {}", s
                    )
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::PartialNetworkInterface,
            ) -> types::builder::PartialNetworkInterface,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/network-interfaces/{iface_id}`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, iface_id, body } = self;
            let iface_id = iface_id.map_err(Error::InvalidRequest)?;
            let body = body
                .and_then(|v| {
                    types::PartialNetworkInterface::try_from(v)
                        .map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!(
                "{}/network-interfaces/{}", client.baseurl, encode_path(& iface_id
                .to_string()),
            );
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_guest_network_interface_by_id",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_guest_pmem_by_id`]

[`Client::put_guest_pmem_by_id`]: super::Client::put_guest_pmem_by_id*/
    #[derive(Debug, Clone)]
    pub struct PutGuestPmemById<'a> {
        client: &'a super::Client,
        id: Result<::std::string::String, String>,
        body: Result<types::builder::Pmem, String>,
    }
    impl<'a> PutGuestPmemById<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                id: Err("id was not initialized".to_string()),
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn id<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<::std::string::String>,
        {
            self.id = value
                .try_into()
                .map_err(|_| {
                    "conversion to `:: std :: string :: String` for id failed"
                        .to_string()
                });
            self
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Pmem>,
            <V as std::convert::TryInto<types::Pmem>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Pmem` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Pmem) -> types::builder::Pmem,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/pmem/{id}`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, id, body } = self;
            let id = id.map_err(Error::InvalidRequest)?;
            let body = body
                .and_then(|v| types::Pmem::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!(
                "{}/pmem/{}", client.baseurl, encode_path(& id.to_string()),
            );
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_guest_pmem_by_id",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_serial_device`]

[`Client::put_serial_device`]: super::Client::put_serial_device*/
    #[derive(Debug, Clone)]
    pub struct PutSerialDevice<'a> {
        client: &'a super::Client,
        body: Result<types::builder::SerialDevice, String>,
    }
    impl<'a> PutSerialDevice<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::SerialDevice>,
            <V as std::convert::TryInto<types::SerialDevice>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `SerialDevice` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::SerialDevice,
            ) -> types::builder::SerialDevice,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/serial`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<()>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::SerialDevice::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/serial", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_serial_device",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::create_snapshot`]

[`Client::create_snapshot`]: super::Client::create_snapshot*/
    #[derive(Debug, Clone)]
    pub struct CreateSnapshot<'a> {
        client: &'a super::Client,
        body: Result<types::builder::SnapshotCreateParams, String>,
    }
    impl<'a> CreateSnapshot<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::SnapshotCreateParams>,
            <V as std::convert::TryInto<
                types::SnapshotCreateParams,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!(
                        "conversion to `SnapshotCreateParams` for body failed: {}", s
                    )
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::SnapshotCreateParams,
            ) -> types::builder::SnapshotCreateParams,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/snapshot/create`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::SnapshotCreateParams::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/snapshot/create", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "create_snapshot",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::load_snapshot`]

[`Client::load_snapshot`]: super::Client::load_snapshot*/
    #[derive(Debug, Clone)]
    pub struct LoadSnapshot<'a> {
        client: &'a super::Client,
        body: Result<types::builder::SnapshotLoadParams, String>,
    }
    impl<'a> LoadSnapshot<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::SnapshotLoadParams>,
            <V as std::convert::TryInto<
                types::SnapshotLoadParams,
            >>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| {
                    format!("conversion to `SnapshotLoadParams` for body failed: {}", s)
                });
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(
                types::builder::SnapshotLoadParams,
            ) -> types::builder::SnapshotLoadParams,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/snapshot/load`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| {
                    types::SnapshotLoadParams::try_from(v).map_err(|e| e.to_string())
                })
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/snapshot/load", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "load_snapshot",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::get_firecracker_version`]

[`Client::get_firecracker_version`]: super::Client::get_firecracker_version*/
    #[derive(Debug, Clone)]
    pub struct GetFirecrackerVersion<'a> {
        client: &'a super::Client,
    }
    impl<'a> GetFirecrackerVersion<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/version`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::FirecrackerVersion>, Error<()>> {
            let Self { client } = self;
            let url = format!("{}/version", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "get_firecracker_version",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::patch_vm`]

[`Client::patch_vm`]: super::Client::patch_vm*/
    #[derive(Debug, Clone)]
    pub struct PatchVm<'a> {
        client: &'a super::Client,
        body: Result<types::builder::Vm, String>,
    }
    impl<'a> PatchVm<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Vm>,
            <V as std::convert::TryInto<types::Vm>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Vm` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Vm) -> types::builder::Vm,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PATCH` request to `/vm`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::Vm::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/vm", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .patch(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "patch_vm",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::get_export_vm_config`]

[`Client::get_export_vm_config`]: super::Client::get_export_vm_config*/
    #[derive(Debug, Clone)]
    pub struct GetExportVmConfig<'a> {
        client: &'a super::Client,
    }
    impl<'a> GetExportVmConfig<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self { client: client }
        }
        ///Sends a `GET` request to `/vm/config`
        pub async fn send(
            self,
        ) -> Result<ResponseValue<types::FullVmConfiguration>, Error<()>> {
            let Self { client } = self;
            let url = format!("{}/vm/config", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .get(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "get_export_vm_config",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                200u16 => ResponseValue::from_response(response).await,
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
    /**Builder for [`Client::put_guest_vsock`]

[`Client::put_guest_vsock`]: super::Client::put_guest_vsock*/
    #[derive(Debug, Clone)]
    pub struct PutGuestVsock<'a> {
        client: &'a super::Client,
        body: Result<types::builder::Vsock, String>,
    }
    impl<'a> PutGuestVsock<'a> {
        pub fn new(client: &'a super::Client) -> Self {
            Self {
                client: client,
                body: Ok(::std::default::Default::default()),
            }
        }
        pub fn body<V>(mut self, value: V) -> Self
        where
            V: std::convert::TryInto<types::Vsock>,
            <V as std::convert::TryInto<types::Vsock>>::Error: std::fmt::Display,
        {
            self.body = value
                .try_into()
                .map(From::from)
                .map_err(|s| format!("conversion to `Vsock` for body failed: {}", s));
            self
        }
        pub fn body_map<F>(mut self, f: F) -> Self
        where
            F: std::ops::FnOnce(types::builder::Vsock) -> types::builder::Vsock,
        {
            self.body = self.body.map(f);
            self
        }
        ///Sends a `PUT` request to `/vsock`
        pub async fn send(self) -> Result<ResponseValue<()>, Error<types::Error>> {
            let Self { client, body } = self;
            let body = body
                .and_then(|v| types::Vsock::try_from(v).map_err(|e| e.to_string()))
                .map_err(Error::InvalidRequest)?;
            let url = format!("{}/vsock", client.baseurl,);
            let mut header_map = ::reqwest::header::HeaderMap::with_capacity(1usize);
            header_map
                .append(
                    ::reqwest::header::HeaderName::from_static("api-version"),
                    ::reqwest::header::HeaderValue::from_static(
                        super::Client::api_version(),
                    ),
                );
            #[allow(unused_mut)]
            let mut request = client
                .client
                .put(url)
                .header(
                    ::reqwest::header::ACCEPT,
                    ::reqwest::header::HeaderValue::from_static("application/json"),
                )
                .json(&body)
                .headers(header_map)
                .build()?;
            let info = OperationInfo {
                operation_id: "put_guest_vsock",
            };
            client.pre(&mut request, &info).await?;
            let result = client.exec(request, &info).await;
            client.post(&result, &info).await?;
            let response = result?;
            match response.status().as_u16() {
                204u16 => Ok(ResponseValue::empty(response)),
                400u16 => {
                    Err(
                        Error::ErrorResponse(
                            ResponseValue::from_response(response).await?,
                        ),
                    )
                }
                _ => Err(Error::UnexpectedResponse(response)),
            }
        }
    }
}
/// Items consumers will typically use such as the Client.
pub mod prelude {
    pub use self::super::Client;
}
