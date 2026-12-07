//! # vivy-re-organ — cơ quan dịch ngược của Vivy-OPC
//!
//! Dùng thẳng lõi của craft-anything (khóa commit `96a37e1`): bộ đọc khoảng 20 định dạng
//! (ELF, PE, Mach-O, DEX, WASM, Java class, ...), disassembler x86/ARM/WASM, phân tích hàm,
//! CFG, call graph, giải mã pseudo-code và sổ bằng chứng. Organ thêm phần của Vivy:
//!
//! * **Cổng rủi ro R0..R3**: mỗi công cụ được gán bậc từ `Effects` của chính nó. Gọi vượt
//!   `max_risk` bị từ chối trước khi engine chạy; chạy mã lạ hoặc đụng thiết bị cần NPS Core
//!   cấp `consent`.
//! * **Danh mục dạng máy**: `re_tools.vrtool` (slot 32 B + bảng id) và `re_tools.opc64`
//!   (`DirectToolSlot` 64 B, dải id `0x5000..`) để DB#1 nạp.
//! * **Biên nhận 64 B** cho mỗi lần gọi (băm FNV-1a của công cụ, tham số, đích, kết quả).
//! * **Không MCP**. Lớp AI của craft có mặt để đủ năng lực, nhưng mọi công cụ gọi model hoặc
//!   agent ngoài bị ép R3: mặc định bộ não là Vivy Core.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use craft_anything_engine::tool::{Effects, Requires, Toolset};
use craft_anything_engine::{
    CallOptions, Caller, Consent, Engine, Session, Settings, ToolOutput, ToolSpec,
};
use serde_json::{Value, json};

/// Commit craft-anything mà organ được kiểm chứng.
pub const CRAFT_ANYTHING_REV: &str = "96a37e17da0eeeca0ca3354e35bbbc37fc5c86f1";
/// Dải `tool_id` dành cho organ dịch ngược trong DB#1.
pub const RE_TOOL_ID_BASE: u16 = 0x5000;
/// `TaskPodId::OpsFileSystem` (pod "Cybersecurity & Algorithm Reverse Engineering" trong atlas).
pub const POD_OPS_FILE_SYSTEM: u8 = 3;
/// `TaskPodId::SoftwareWebUi`.
pub const POD_SOFTWARE_WEB_UI: u8 = 7;

/// FNV-1a 64-bit, giống `vivy_opc_core::fnv1a_64`.
#[must_use]
pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Bậc rủi ro Vivy (risk policy) suy ra từ `Effects` của công cụ craft.
///
/// * R0: chỉ đọc / ghi sổ bằng chứng trong phiên.
/// * R1: sửa chú thích đích hoặc ghi file trong workspace.
/// * R2: khởi chạy tiến trình phân tích cục bộ, có thể bỏ dữ liệu.
/// * R3: chạy mã của đích, đụng thiết bị, hoặc ra mạng.
#[must_use]
pub fn risk_tier(e: Effects) -> u8 {
    if e.intersects(
        Effects::EXECUTES_FOREIGN_CODE | Effects::MUTATES_DEVICE | Effects::ACCESSES_NETWORK,
    ) {
        3
    } else if e.intersects(Effects::LAUNCHES_PROCESS | Effects::MAY_DISCARD_DATA) {
        2
    } else if e.intersects(Effects::MUTATES_TARGET | Effects::WRITES_FILESYSTEM) {
        1
    } else {
        0
    }
}

/// Mã số toolset ổn định (vị trí trong `Toolset::ALL` + 1; nhóm tùy biến = 255).
#[must_use]
pub fn toolset_code(t: Toolset) -> u8 {
    Toolset::ALL
        .iter()
        .position(|x| *x == t)
        .map_or(255, |i| u8::try_from(i + 1).unwrap_or(255))
}

/// Mã loại yêu cầu: 0 không gì · 1 cần mở đích · 2 Ghidra · 3 engine ngoài · 4 hệ điều hành cụ thể.
#[must_use]
pub fn requires_code(r: Requires) -> u8 {
    match r {
        Requires::Nothing => 0,
        Requires::Target => 1,
        Requires::Ghidra => 2,
        Requires::Engine(_) => 3,
        Requires::Os(_) => 4,
    }
}

/// Pod Vivy của một toolset: web/JS về `SoftwareWebUi`, còn lại về pod dịch ngược.
#[must_use]
pub fn pod_of(t: Toolset) -> u8 {
    match t {
        Toolset::Browser | Toolset::Javascript => POD_SOFTWARE_WEB_UI,
        _ => POD_OPS_FILE_SYSTEM,
    }
}

/// Công cụ của lớp AI craft gọi model hoặc agent bên ngoài: Vivy ép lên R3 (cần NPS Core đồng ý),
/// vì bộ não mặc định là Vivy Core, không phải model của craft.
pub const EXTERNAL_AI_TOOLS: &[&str] = &[
    "ai_model_options_set",
    "ai_model_options_show",
    "ai_model_set",
    "ai_models_list",
    "assets_key_remove",
    "assets_key_set",
    "assets_key_status",
    "assets_image_generate",
    "assets_model_generate",
    "project_builder_set",
    "rebuild_start",
    "rebuild_stop",
];

/// Một mục trong danh mục công cụ của organ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReToolEntry {
    pub id: String,
    pub toolset: String,
    pub toolset_code: u8,
    pub effects: u16,
    pub requires: u8,
    pub risk_tier: u8,
    pub pod: u8,
    /// Gọi model/agent bên ngoài (`EXTERNAL_AI_TOOLS`).
    pub external_ai: bool,
}

impl ReToolEntry {
    fn from_spec(s: &ToolSpec) -> Self {
        let external_ai = EXTERNAL_AI_TOOLS.contains(&s.id);
        Self {
            id: s.id.to_string(),
            toolset: s.toolset.id().to_string(),
            toolset_code: toolset_code(s.toolset),
            effects: s.effects.bits(),
            requires: requires_code(s.requires),
            risk_tier: if external_ai { 3 } else { risk_tier(s.effects) },
            pod: pod_of(s.toolset),
            external_ai,
        }
    }

    /// Kết quả mang nội dung lấy từ đích → Vivy phải coi là dữ liệu thụ động (`PASSIVE_DATA`).
    #[must_use]
    pub const fn carries_target_content(&self) -> bool {
        self.effects & Effects::CARRIES_TARGET_CONTENT.bits() != 0
    }

    /// Slot 64 B đúng bố cục `#[repr(C)]` của `vivy_opc_core::DirectToolSlot`.
    /// `reserved[0..2]` (byte 44..46) = (chính sách hoãn, mặt nạ pod) theo `deferred_tools`;
    /// `reserved[2..14]` (byte 46..58) = toolset, requires, effects, FNV(id) của organ.
    #[must_use]
    pub fn to_opc_tool_slot(&self, index: u16) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0..2].copy_from_slice(&RE_TOOL_ID_BASE.saturating_add(index).to_le_bytes());
        b[2] = 2; // organ_kind: External Software Organ (tiến trình re-organ)
        b[3] = 1; // hop_count: gọi trực tiếp
        let code = format!("re.{}", self.id);
        let n = code.len().min(28);
        b[4..4 + n].copy_from_slice(&code.as_bytes()[..n]);
        b[32] = self.risk_tier;
        b[33] = u8::from(
            self.effects & (Effects::WRITES_FILESYSTEM.bits() | Effects::LAUNCHES_PROCESS.bits())
                != 0,
        );
        // p95_latency_us (36..40), success (40..42) và utility (42..44) để 0: NPS Core đo từ biên nhận thật.
        b[44] = 2; // ToolDeferralPolicy::OnDemandSearchOnly
        b[45] = 1u8 << (self.pod - 1);
        b[46] = self.toolset_code;
        b[47] = self.requires;
        b[48..50].copy_from_slice(&self.effects.to_le_bytes());
        b[50..58].copy_from_slice(&fnv1a_64(self.id.as_bytes()).to_le_bytes());
        b[58] = u8::from(self.external_ai);
        b
    }
}

/// Ảnh danh mục `.vrtool`: header 32 B (`VRETOOL1`), slot 32 B mỗi công cụ, bảng id, footer FNV.
#[must_use]
pub fn encode_vrtool(entries: &[ReToolEntry]) -> Vec<u8> {
    let mut strtab = Vec::new();
    let mut slots = Vec::with_capacity(entries.len() * 32);
    for (i, e) in entries.iter().enumerate() {
        let mut s = [0u8; 32];
        s[0..2].copy_from_slice(&u16::try_from(i + 1).unwrap_or(u16::MAX).to_le_bytes());
        s[2] = e.toolset_code;
        s[3] = e.requires;
        s[4] = e.risk_tier;
        s[5] = e.pod;
        s[6..8].copy_from_slice(&e.effects.to_le_bytes());
        s[8..16].copy_from_slice(&fnv1a_64(e.id.as_bytes()).to_le_bytes());
        s[16..20].copy_from_slice(
            &u32::try_from(strtab.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        s[20..22].copy_from_slice(&u16::try_from(e.id.len()).unwrap_or(u16::MAX).to_le_bytes());
        s[22] = u8::from(e.external_ai);
        strtab.extend_from_slice(e.id.as_bytes());
        slots.extend_from_slice(&s);
    }
    let mut buf = Vec::with_capacity(32 + slots.len() + strtab.len() + 8);
    buf.extend_from_slice(b"VRETOOL1");
    buf.extend_from_slice(
        &u32::try_from(entries.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    buf.extend_from_slice(
        &u32::try_from(strtab.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    buf.extend_from_slice(&fnv1a_64(CRAFT_ANYTHING_REV.as_bytes()).to_le_bytes());
    buf.resize(32, 0);
    buf.extend_from_slice(&slots);
    buf.extend_from_slice(&strtab);
    let footer = fnv1a_64(&buf);
    buf.extend_from_slice(&footer.to_le_bytes());
    buf
}

/// Quyền gọi do NPS Core cấp cho một lần gọi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval {
    /// Bậc rủi ro tối đa được phép (0..3).
    pub max_risk: u8,
    /// NPS Core / chủ sở hữu đã đồng ý cho công cụ chạy mã của đích hoặc đụng thiết bị.
    pub consent: bool,
    /// Cho phép nhìn vào bên trong đích (chế độ deep của craft). Tắt = clean room.
    pub deep: bool,
}

impl Default for Approval {
    /// Mặc định an toàn: chỉ R0, không chạy mã lạ, được nhìn vào bên trong để dịch ngược.
    fn default() -> Self {
        Self {
            max_risk: 0,
            consent: false,
            deep: true,
        }
    }
}

/// Trạng thái biên nhận.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptStatus {
    Ok = 0,
    ToolError = 1,
    DeniedRisk = 2,
    UnknownTool = 3,
}

/// Biên nhận 64 B cho một lần gọi công cụ.
///
/// `0 "VRER" · 4 u8 status · 5 u8 risk · 6 u8 toolset · 7 u8 flags(bit0 passive_data, bit1 deep, bit2 consent)
///  8 u64 tool_fnv · 16 u64 params_fnv · 24 u64 target_fnv · 32 u64 output_fnv · 40 u64 unix_ms
///  48 u32 duration_us · 52 u16 error_code_fnv16 · 54 [u8;10] 0`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    pub status: ReceiptStatus,
    pub risk: u8,
    pub toolset: u8,
    pub flags: u8,
    pub tool_fnv: u64,
    pub params_fnv: u64,
    pub target_fnv: u64,
    pub output_fnv: u64,
    pub unix_ms: u64,
    pub duration_us: u32,
    pub error_code: u16,
}

impl Receipt {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0..4].copy_from_slice(b"VRER");
        b[4] = self.status as u8;
        b[5] = self.risk;
        b[6] = self.toolset;
        b[7] = self.flags;
        b[8..16].copy_from_slice(&self.tool_fnv.to_le_bytes());
        b[16..24].copy_from_slice(&self.params_fnv.to_le_bytes());
        b[24..32].copy_from_slice(&self.target_fnv.to_le_bytes());
        b[32..40].copy_from_slice(&self.output_fnv.to_le_bytes());
        b[40..48].copy_from_slice(&self.unix_ms.to_le_bytes());
        b[48..52].copy_from_slice(&self.duration_us.to_le_bytes());
        b[52..54].copy_from_slice(&self.error_code.to_le_bytes());
        b
    }
}

/// Kết quả một lần gọi qua organ.
#[derive(Debug, Clone)]
pub struct ReCall {
    pub output: Value,
    pub receipt: Receipt,
}

/// Cơ quan dịch ngược: engine craft-anything + cổng Vivy.
pub struct ReOrgan {
    engine: Arc<Engine>,
    receipts_path: Option<PathBuf>,
}

impl std::fmt::Debug for ReOrgan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReOrgan")
            .field("tools", &self.engine.registry().len())
            .finish()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl ReOrgan {
    /// Dựng engine như craft-anything-cli (không mở MCP). Công cụ lớp AI có mặt để đủ năng lực,
    /// nhưng cái nào gọi model/agent ngoài bị ép R3: mặc định Vivy Core là bộ não.
    /// `deep` = cho phép nhìn vào bên trong đích (mặc định của organ, vì mục đích là dịch ngược).
    #[must_use]
    pub fn new(deep: bool) -> Self {
        let mut session = Session::new(Settings::load());
        session.deep_for_run = Some(deep);
        let plugins = craft_anything_engine::plugins::install(&mut session);
        // Như craft-anything-cli: công cụ lớp AI + setup. Công cụ gọi model/agent ngoài bị ép R3.
        let mut extra = craft_anything_ai::tools();
        extra.extend(craft_anything_setup::tools::specs());
        Self {
            engine: Engine::shared_with(session, extra, plugins),
            receipts_path: None,
        }
    }

    /// Ghi nối biên nhận 64 B vào sổ (append-only).
    #[must_use]
    pub fn with_receipts(mut self, path: PathBuf) -> Self {
        self.receipts_path = Some(path);
        self
    }

    /// Toàn bộ công cụ organ phơi ra, theo thứ tự registry (tất định).
    #[must_use]
    pub fn catalog(&self) -> Vec<ReToolEntry> {
        self.engine
            .registry()
            .all()
            .iter()
            .map(ReToolEntry::from_spec)
            .collect()
    }

    #[must_use]
    pub fn input_schema(&self, id: &str) -> Option<Value> {
        let spec = self.engine.registry().get(id)?;
        Some(self.engine.registry().input_schema(spec))
    }

    fn options(approval: Approval) -> CallOptions<'static> {
        let consent = if approval.consent {
            Consent::Granted
        } else {
            Consent::NotAsked
        };
        CallOptions::new(Caller::Agent).with_consent(consent)
    }

    fn record(&self, r: &Receipt) {
        if let Some(p) = &self.receipts_path {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
                let _ = io::Write::write_all(&mut f, &r.to_bytes());
            }
        }
    }

    /// Gọi một công cụ qua cổng Vivy. `target`: file/thư mục cần mở trước (như CLI gốc).
    pub fn call(
        &self,
        id: &str,
        params: Value,
        target: Option<&Path>,
        approval: Approval,
    ) -> ReCall {
        let t0 = Instant::now();
        let params_fnv = fnv1a_64(params.to_string().as_bytes());
        let target_fnv = target.map_or(0, |p| fnv1a_64(p.to_string_lossy().as_bytes()));
        let mut flags = (u8::from(approval.deep) << 1) | (u8::from(approval.consent) << 2);
        let Some(spec) = self.engine.registry().get(id).copied() else {
            let receipt = Receipt {
                status: ReceiptStatus::UnknownTool,
                risk: 0,
                toolset: 0,
                flags,
                tool_fnv: fnv1a_64(id.as_bytes()),
                params_fnv,
                target_fnv,
                output_fnv: 0,
                unix_ms: now_ms(),
                duration_us: 0,
                error_code: 0,
            };
            self.record(&receipt);
            return ReCall {
                output: json!({"error": {"code": "unknown_tool", "tool": id}}),
                receipt,
            };
        };
        let entry = ReToolEntry::from_spec(&spec);
        if entry.carries_target_content() {
            flags |= 1;
        }
        let mut receipt = Receipt {
            status: ReceiptStatus::Ok,
            risk: entry.risk_tier,
            toolset: entry.toolset_code,
            flags,
            tool_fnv: fnv1a_64(id.as_bytes()),
            params_fnv,
            target_fnv,
            output_fnv: 0,
            unix_ms: now_ms(),
            duration_us: 0,
            error_code: 0,
        };
        if entry.risk_tier > approval.max_risk {
            receipt.status = ReceiptStatus::DeniedRisk;
            self.record(&receipt);
            let output = json!({"error": {
                "code": "vivy_risk_gate",
                "tool": id,
                "risk_tier": format!("R{}", entry.risk_tier),
                "max_risk": format!("R{}", approval.max_risk),
                "message": "NPS Core chưa cấp quyền cho bậc rủi ro này"
            }});
            return ReCall { output, receipt };
        }
        let opts = || Self::options(approval);
        let run = || self.engine.call(id, params.clone(), opts());
        let result = match target {
            Some(path) => {
                let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
                match self
                    .engine
                    .call("core_target_open", json!({"path": abs}), opts())
                {
                    Ok(_) => {
                        let out = run();
                        let _ = self.engine.call("core_target_close", json!({}), opts());
                        out
                    }
                    Err(e) => Err(e),
                }
            }
            None => run(),
        };
        let output = match result {
            Ok(o) => ToolOutput::to_json(&o),
            Err(e) => {
                receipt.status = ReceiptStatus::ToolError;
                let v = json!({"error": e});
                receipt.error_code =
                    u16::try_from(fnv1a_64(v["error"]["code"].to_string().as_bytes()) & 0xFFFF)
                        .unwrap_or(0);
                v
            }
        };
        receipt.output_fnv = fnv1a_64(output.to_string().as_bytes());
        receipt.duration_us = u32::try_from(t0.elapsed().as_micros()).unwrap_or(u32::MAX);
        self.record(&receipt);
        ReCall { output, receipt }
    }

    /// `organ_elf_pe_cfg_disasm`: nhận diện → section/segment → danh sách hàm → call graph từ
    /// entry point → mã máy của các hàm thật đầu tiên (bỏ stub PLT/thunk), gộp một báo cáo.
    /// Mọi bước là R0, chỉ đọc. `options`: `max_functions` (1..2000, mặc định 200),
    /// `disassemble` (0..50, mặc định 3), `max_nodes` cho call graph (mặc định 200).
    pub fn elf_pe_cfg_disasm(&self, target: &Path, options: &Value) -> Value {
        let approval = Approval::default();
        let limit = options
            .get("max_functions")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(1, 2000);
        let disasm_n = usize::try_from(
            options
                .get("disassemble")
                .and_then(Value::as_u64)
                .unwrap_or(3)
                .min(50),
        )
        .unwrap_or(3);
        let max_nodes = options
            .get("max_nodes")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(1, 20_000);
        let mut steps = serde_json::Map::new();
        let mut receipts = Vec::new();
        let mut push = |name: &str, c: &ReCall| {
            receipts.push(json!({
                "step": name,
                "status": c.receipt.status as u8,
                "risk": format!("R{}", c.receipt.risk),
                "output_fnv": format!("{:016x}", c.receipt.output_fnv),
                "duration_us": c.receipt.duration_us
            }));
            steps.insert(name.to_string(), c.output.clone());
        };
        let triage = self.call("core_target_triage", json!({}), Some(target), approval);
        let entry = triage.output["result"]["entry_point"]
            .as_str()
            .map(str::to_string);
        push("triage", &triage);
        push(
            "sections",
            &self.call("native_sections_list", json!({}), Some(target), approval),
        );

        // Trang đầu cho báo cáo; quét tiếp các trang để chọn hàm thật (không phải stub) cần disassemble.
        let mut picked: Vec<String> = Vec::new();
        let mut offset = 0u64;
        let mut first_page = true;
        loop {
            let page = self.call(
                "native_functions_list",
                json!({"limit": limit, "offset": offset}),
                Some(target),
                approval,
            );
            let funcs = page.output["result"]["functions"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            for f in &funcs {
                let stub =
                    matches!(f["found_by"].as_str(), Some("stub")) || !f["thunk_of"].is_null();
                if !stub
                    && picked.len() < disasm_n
                    && let Some(a) = f["address"].as_str()
                {
                    picked.push(a.to_string());
                }
            }
            let next = page.output["coverage"]["next_offset"].as_u64();
            if first_page {
                push("functions", &page);
                first_page = false;
            }
            match next {
                Some(n) if picked.len() < disasm_n && !funcs.is_empty() && n > offset => offset = n,
                _ => break,
            }
        }
        if let Some(addr) = entry.as_deref().or(picked.first().map(String::as_str)) {
            let cg = self.call(
                "native_call_graph_show",
                json!({"address": addr, "max_nodes": max_nodes}),
                Some(target),
                approval,
            );
            push("call_graph", &cg);
        }
        for addr in &picked {
            let c = self.call(
                "native_function_disassemble",
                json!({"function": addr}),
                Some(target),
                approval,
            );
            push(&format!("disassemble_{addr}"), &c);
        }
        json!({
            "tool": "organ_elf_pe_cfg_disasm",
            "engine": {"name": "craft-anything", "rev": CRAFT_ANYTHING_REV},
            "passive_data": true,
            "entry_point": entry,
            "steps": steps,
            "receipts": receipts
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risk_mapping_follows_effects() {
        assert_eq!(risk_tier(Effects::EVIDENCE), 0);
        assert_eq!(risk_tier(Effects::EVIDENCE | Effects::MUTATES_TARGET), 1);
        assert_eq!(risk_tier(Effects::NATIVE_EVIDENCE), 2);
        assert_eq!(risk_tier(Effects::NETWORK_EVIDENCE), 3);
        assert_eq!(risk_tier(Effects::EXECUTES_FOREIGN_CODE), 3);
    }

    #[test]
    fn opc_slot_layout() {
        let e = ReToolEntry {
            id: "native_sections_list".into(),
            toolset: "native".into(),
            toolset_code: 2,
            effects: Effects::EVIDENCE.bits(),
            requires: 1,
            risk_tier: 0,
            pod: POD_OPS_FILE_SYSTEM,
            external_ai: false,
        };
        let b = e.to_opc_tool_slot(5);
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 0x5005);
        assert_eq!(&b[4..27], b"re.native_sections_list");
        assert_eq!(b[44], 2);
        assert_eq!(b[45], 0b100, "pod mask bit for OpsFileSystem");
        assert_eq!(&b[34..36], &[0, 0]);
    }

    #[test]
    fn vrtool_has_footer_and_counts() {
        let e = ReToolEntry {
            id: "a".into(),
            toolset: "core".into(),
            toolset_code: 1,
            effects: 0,
            requires: 0,
            risk_tier: 0,
            pod: 3,
            external_ai: false,
        };
        let b = encode_vrtool(&[
            e.clone(),
            ReToolEntry {
                id: "bb".into(),
                ..e
            },
        ]);
        assert_eq!(&b[0..8], b"VRETOOL1");
        assert_eq!(b.len(), 32 + 2 * 32 + 3 + 8);
        let body = &b[..b.len() - 8];
        assert_eq!(fnv1a_64(body).to_le_bytes(), b[b.len() - 8..]);
    }
}
