//! Phân loại mục ECC về đúng kiến trúc Vivy-OPC:
//! * 7 `TaskPod` (đồng bộ 1–1 với `deferred_tools::TaskPodId` và `cautreo-core::epistemic_atlas`).
//! * 6 `Division` (đồng bộ với `vivy_opc_core::DivisionId`).
//! * Cờ năng lực, cờ MCP và bậc rủi ro R0..R3 theo risk policy.
//!
//! Phân loại là luật từ khóa tất định (không gọi model), để kết quả tái lập được byte-đối-byte.

/// `TaskPodId` của Vivy-OPC (giá trị u8 giữ nguyên).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskPod {
    NpsSafety = 1,
    SoftwareBackend = 2,
    OpsFileSystem = 3,
    MathLogicData = 4,
    LanguageViMulti = 5,
    CreativeEditorial = 6,
    SoftwareWebUi = 7,
}

impl TaskPod {
    pub const ALL: [TaskPod; 7] = [
        TaskPod::NpsSafety,
        TaskPod::SoftwareBackend,
        TaskPod::OpsFileSystem,
        TaskPod::MathLogicData,
        TaskPod::LanguageViMulti,
        TaskPod::CreativeEditorial,
        TaskPod::SoftwareWebUi,
    ];

    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(TaskPod::NpsSafety),
            2 => Some(TaskPod::SoftwareBackend),
            3 => Some(TaskPod::OpsFileSystem),
            4 => Some(TaskPod::MathLogicData),
            5 => Some(TaskPod::LanguageViMulti),
            6 => Some(TaskPod::CreativeEditorial),
            7 => Some(TaskPod::SoftwareWebUi),
            _ => None,
        }
    }

    /// Mã bundle giống `TaskPodId::bundle_id` của Vivy-OPC.
    #[must_use]
    pub const fn bundle_id(self) -> &'static str {
        match self {
            TaskPod::NpsSafety => "pod.core.nps_safety",
            TaskPod::SoftwareBackend => "pod.software.backend",
            TaskPod::OpsFileSystem => "pod.ops.file_system",
            TaskPod::MathLogicData => "pod.math.logic_data",
            TaskPod::LanguageViMulti => "pod.language.vi_multi",
            TaskPod::CreativeEditorial => "pod.creative.editorial",
            TaskPod::SoftwareWebUi => "pod.software.web_ui",
        }
    }

    const fn keywords(self) -> &'static [&'static str] {
        match self {
            TaskPod::NpsSafety => &[
                "security",
                "secure",
                "vulnerab",
                "threat",
                "owasp",
                "injection",
                "secret",
                "compliance",
                "privacy",
                "guard",
                "safety",
                "exploit",
                "pentest",
                "attack",
                "sanitiz",
                "permission",
                "credential",
                "shield",
                "harden",
                "cve",
            ],
            TaskPod::SoftwareWebUi => &[
                "frontend",
                "react",
                "vue",
                "angular",
                "svelte",
                "css",
                "tailwind",
                "nextjs",
                "next.js",
                "browser",
                "accessibility",
                "a11y",
                "wcag",
                "component",
                "html",
                "ui",
                "ux",
                "figma",
                "mobile",
                "flutter",
                "swiftui",
                "android",
                "ios",
            ],
            TaskPod::SoftwareBackend => &[
                "api",
                "backend",
                "database",
                "sql",
                "postgres",
                "rust",
                "golang",
                "java",
                "python",
                "kotlin",
                "django",
                "spring",
                "server",
                "typescript",
                "refactor",
                "tdd",
                "test",
                "architecture",
                "build",
                "compile",
                "bug",
                "debug",
                "code",
                "review",
                "cpp",
                "csharp",
                "dotnet",
                "laravel",
                "rails",
                "graphql",
                "orm",
            ],
            TaskPod::OpsFileSystem => &[
                "deploy",
                "docker",
                "kubernetes",
                "k8s",
                "devops",
                "git",
                "infra",
                "terraform",
                "shell",
                "bash",
                "release",
                "monitor",
                "observab",
                "worktree",
                "tmux",
                "pipeline",
                "ci/cd",
                "cicd",
                "linux",
                "cloud",
                "aws",
                "gcp",
                "azure",
                "install",
                "hook",
                "session",
                "cost",
            ],
            TaskPod::MathLogicData => &[
                "data",
                "analytics",
                "math",
                "statistic",
                "pandas",
                "quant",
                "finance",
                "research",
                "eval",
                "benchmark",
                "metric",
                "ml",
                "machine learning",
                "pytorch",
                "training",
                "dataset",
                "scrap",
                "market",
                "trading",
            ],
            TaskPod::LanguageViMulti => &[
                "translat",
                "language",
                "i18n",
                "l10n",
                "localiz",
                "multilingual",
                "vietnamese",
                "chinese",
                "japanese",
                "korean",
            ],
            TaskPod::CreativeEditorial => &[
                "writing",
                "content",
                "blog",
                "article",
                "documentation",
                "docs",
                "marketing",
                "copywrit",
                "seo",
                "video",
                "social",
                "newsletter",
                "brand",
                "storytell",
                "presentation",
                "slides",
                "editorial",
                "tweet",
                "linkedin",
                "readme",
            ],
        }
    }
}

/// `DivisionId` của Vivy-OPC (giá trị u8 giữ nguyên).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Division {
    ExecutiveAndProductCore = 1,
    CoreEngineeringAndSystems = 2,
    DesignVisualAndVideoStudio = 3,
    TribunalQaAndCyberSecurity = 4,
    DataQuantAndSmeOperations = 5,
    FoundryAndToolEvolution = 6,
}

impl Division {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Division::ExecutiveAndProductCore,
            2 => Division::CoreEngineeringAndSystems,
            3 => Division::DesignVisualAndVideoStudio,
            4 => Division::TribunalQaAndCyberSecurity,
            5 => Division::DataQuantAndSmeOperations,
            _ => Division::FoundryAndToolEvolution,
        }
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Division::ExecutiveAndProductCore => "DIV01_EXEC_PROD",
            Division::CoreEngineeringAndSystems => "DIV02_CORE_ENG",
            Division::DesignVisualAndVideoStudio => "DIV03_DESIGN_MEDIA",
            Division::TribunalQaAndCyberSecurity => "DIV04_TRIBUNAL_SEC",
            Division::DataQuantAndSmeOperations => "DIV05_DATA_SME_OPS",
            Division::FoundryAndToolEvolution => "DIV06_FOUNDRY_EVO",
        }
    }
}

/// Cờ năng lực của một slot ECC (u16).
pub mod flags {
    /// Nội dung tham chiếu công cụ MCP (`mcp__…`, "MCP server").
    pub const NEEDS_MCP: u16 = 1 << 0;
    /// Bị cắt khỏi đường định tuyến mặc định vì phụ thuộc MCP (chỉ bật khi được cho phép).
    pub const MCP_PRUNED: u16 = 1 << 1;
    /// Agent khai báo quyền ghi file (Write/Edit/MultiEdit/NotebookEdit).
    pub const WRITES_FILES: u16 = 1 << 2;
    /// Agent khai báo quyền chạy shell (Bash/PowerShell).
    pub const RUNS_SHELL: u16 = 1 << 3;
    /// Mô tả yêu cầu kích hoạt chủ động ("PROACTIVELY").
    pub const PROACTIVE: u16 = 1 << 4;
    /// Skill có thư mục tham chiếu phụ (references/, scripts/...).
    pub const HAS_REFERENCES: u16 = 1 << 5;
    /// Lệnh legacy (commands/*.md) – shim cũ của ECC.
    pub const LEGACY_SHIM: u16 = 1 << 6;
    /// Chỉ đọc (không ghi, không shell).
    pub const READ_ONLY: u16 = 1 << 7;
    /// Có thao tác ra bên ngoài/khó đảo ngược (deploy, publish, release, push...).
    pub const EXTERNAL_EFFECT: u16 = 1 << 8;
}

/// Kết quả phân loại một mục.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classification {
    pub pod: TaskPod,
    pub division: Division,
    pub risk_tier: u8,
    pub flags: u16,
}

fn count_hits(text: &str, keywords: &[&str]) -> u32 {
    keywords
        .iter()
        .map(|k| {
            if k.len() <= 3 {
                // Từ khóa ngắn ("ui", "ml", "api", "git") phải là trọn từ để tránh khớp nhầm.
                u32::from(
                    text.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|w| w == *k),
                )
            } else {
                u32::from(text.contains(k))
            }
        })
        .sum()
}

/// Chọn `TaskPod` có điểm từ khóa cao nhất. Tên (`name`) được tính trọng số gấp 3 so với mô tả.
#[must_use]
pub fn pick_pod(name: &str, description: &str) -> TaskPod {
    let name_l = name.to_ascii_lowercase().replace(['-', '_'], " ");
    let desc_l = description.to_ascii_lowercase();
    let mut best = TaskPod::SoftwareBackend;
    let mut best_score = 0u32;
    for pod in TaskPod::ALL {
        let score = 3 * count_hits(&name_l, pod.keywords()) + count_hits(&desc_l, pod.keywords());
        if score > best_score {
            best = pod;
            best_score = score;
        }
    }
    best
}

const EXEC_WORDS: &[&str] = &[
    "plan",
    "product",
    "strategy",
    "roadmap",
    "business",
    "prd",
    "spec",
    "orchestrat",
    "chief",
    "founder",
    "pitch",
];
const FOUNDRY_WORDS: &[&str] = &[
    "skill", "agent", "harness", "learn", "instinct", "evolv", "prompt", "context", "memory",
    "loop", "eval",
];
const DESIGN_WORDS: &[&str] = &[
    "design",
    "ux",
    "visual",
    "video",
    "brand",
    "creative",
    "image",
    "animation",
    "figma",
];

/// Ánh xạ `TaskPod` + từ khóa → `Division`.
#[must_use]
pub fn pick_division(pod: TaskPod, name: &str, description: &str) -> Division {
    let name_l = name.to_ascii_lowercase().replace(['-', '_'], " ");
    let text = format!("{name_l} {}", description.to_ascii_lowercase());
    if pod == TaskPod::NpsSafety {
        return Division::TribunalQaAndCyberSecurity;
    }
    let exec = count_hits(&name_l, EXEC_WORDS);
    let foundry = count_hits(&name_l, FOUNDRY_WORDS);
    if exec > 0 && exec >= foundry {
        return Division::ExecutiveAndProductCore;
    }
    if foundry > 0 {
        return Division::FoundryAndToolEvolution;
    }
    match pod {
        TaskPod::SoftwareWebUi | TaskPod::CreativeEditorial => {
            if count_hits(&text, DESIGN_WORDS) > 0 || pod == TaskPod::CreativeEditorial {
                Division::DesignVisualAndVideoStudio
            } else {
                Division::CoreEngineeringAndSystems
            }
        }
        TaskPod::MathLogicData => Division::DataQuantAndSmeOperations,
        TaskPod::LanguageViMulti => Division::ExecutiveAndProductCore,
        TaskPod::OpsFileSystem | TaskPod::SoftwareBackend => Division::CoreEngineeringAndSystems,
        TaskPod::NpsSafety => Division::TribunalQaAndCyberSecurity,
    }
}

/// Phát hiện phụ thuộc MCP trong thân `.md` (để cắt khỏi định tuyến mặc định).
#[must_use]
pub fn mentions_mcp(body: &str) -> bool {
    body.contains("mcp__")
        || body.contains("MCP server")
        || body.contains("mcp_servers")
        || body.contains(".mcp.json")
}

const EXTERNAL_WORDS: &[&str] = &[
    "deploy",
    "publish",
    "release",
    "git push",
    "send email",
    "post to",
    "payment",
    "production",
];

/// Phân loại đầy đủ một mục từ siêu dữ liệu và thân văn bản.
#[must_use]
pub fn classify(name: &str, description: &str, tools: &[String], body: &str) -> Classification {
    let pod = pick_pod(name, description);
    let division = pick_division(pod, name, description);
    let mut f = 0u16;
    if mentions_mcp(body) || mentions_mcp(description) {
        f |= flags::NEEDS_MCP | flags::MCP_PRUNED;
    }
    let writes = tools
        .iter()
        .any(|t| matches!(t.as_str(), "Write" | "Edit" | "MultiEdit" | "NotebookEdit"));
    let shell = tools
        .iter()
        .any(|t| matches!(t.as_str(), "Bash" | "PowerShell"));
    if writes {
        f |= flags::WRITES_FILES;
    }
    if shell {
        f |= flags::RUNS_SHELL;
    }
    if !tools.is_empty() && !writes && !shell {
        f |= flags::READ_ONLY;
    }
    if description.contains("PROACTIVELY") {
        f |= flags::PROACTIVE;
    }
    let desc_l = description.to_ascii_lowercase();
    let external = count_hits(&desc_l, EXTERNAL_WORDS) > 0;
    if external {
        f |= flags::EXTERNAL_EFFECT;
    }
    // R0 observe · R1 thao tác đảo ngược được trong workspace · R2 sửa hệ thống/cài đặt · R3 tác động ra ngoài.
    let risk_tier = if external {
        3
    } else if shell {
        2
    } else {
        u8::from(writes)
    };
    Classification {
        pod,
        division,
        risk_tier,
        flags: f,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_reviewer_goes_to_tribunal() {
        let c = classify(
            "security-reviewer",
            "Security vulnerability detection and OWASP review.",
            &["Read".into(), "Grep".into()],
            "",
        );
        assert_eq!(c.pod, TaskPod::NpsSafety);
        assert_eq!(c.division, Division::TribunalQaAndCyberSecurity);
        assert_eq!(c.risk_tier, 0);
        assert_ne!(c.flags & flags::READ_ONLY, 0);
    }

    #[test]
    fn frontend_skill_goes_to_web_ui() {
        assert_eq!(
            pick_pod("frontend-patterns", "React and Next.js component patterns"),
            TaskPod::SoftwareWebUi
        );
    }

    #[test]
    fn short_keywords_need_whole_word() {
        // "guide" chứa "ui" nhưng không phải trọn từ "ui".
        assert_eq!(count_hits("a guide", &["ui"]), 0);
        assert_eq!(count_hits("the ui layer", &["ui"]), 1);
    }

    #[test]
    fn mcp_body_is_pruned() {
        let c = classify("x", "y", &[], "use mcp__github__create_issue to file");
        assert_eq!(c.flags & flags::MCP_PRUNED, flags::MCP_PRUNED);
    }

    #[test]
    fn shell_agent_is_r2_and_deploy_is_r3() {
        assert_eq!(classify("a", "builds", &["Bash".into()], "").risk_tier, 2);
        assert_eq!(
            classify("a", "Deploy to production", &["Bash".into()], "").risk_tier,
            3
        );
    }
}
