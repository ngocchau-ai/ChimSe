//! Step 7 & Step 8 — Autonomous VPS Organism, Messaging & Voice-Call Gateway Bridge,
//! Hard Budget/Quota Governor, Day-0 `Company Genesis Charter` (5 Strategic Pillars:
//! What the company does, What products it builds, Who the customers are, Who the competitors are,
//! What we Copy vs. What we Diverge on), and Zero-Idle Perpetual Work Loop (`5-Tier Autonomous Drive`).

use crate::{fnv1a_64, unpack_tag, DivisionId, EndogenousSuperMemory};

/// Competitor intelligence entry defined during Day-0 Company Genesis.
#[derive(Debug, Clone)]
pub struct CompetitorBenchmark {
    pub competitor_code: String,
    pub strengths_to_copy: Vec<String>,
    pub weaknesses_to_diverge_and_attack: Vec<String>,
}

/// Day-0 Company Genesis & North-Star Charter (`5 Strategic Pillars`).
/// Allows `Vivy-OPC` to autonomously synthesize multi-product plans, roadmaps, and draft missions
/// without being limited to single user-prompted tasks.
#[derive(Debug, Clone)]
pub struct CompanyGenesisCharter {
    /// Pillar 1: Công ty làm gì? (Core Mission & Industry Domain)
    pub company_mission_code: String,
    /// Pillar 2: Sản phẩm là gì? (Core Product Portfolio & Flywheel)
    pub target_products: Vec<String>,
    /// Pillar 3: Đối tượng khách hàng là ai? (Target Customer Persona & Core Pain Points)
    pub target_customer_persona: String,
    /// Pillar 4: Đối thủ là ai? (Competitor Landscape & Structural Flaws)
    pub competitors: Vec<CompetitorBenchmark>,
    /// Pillar 5A: Chúng ta SAO CHÉP chuẩn mực đã kiểm chứng nào? (Verified Industry Standards to Emulate)
    pub copy_verified_standards: Vec<String>,
    /// Pillar 5B: Chúng ta LÀM KHÁC ĐI ở mũi nhọn nào để thắng tuyệt đối? (Contrarian Wedges)
    pub diverge_contrarian_wedges: Vec<String>,
    /// Anti-Goals: Những thứ tuyệt đối cấm làm để không biến chất sản phẩm
    pub forbidden_anti_goals: Vec<String>,
}

impl CompanyGenesisCharter {
    /// Default Day-0 Genesis Charter for the `91s03 + Companion SaaS` SME Ecosystem.
    pub fn default_91s_ecosystem_charter() -> Self {
        CompanyGenesisCharter {
            company_mission_code: "CROSS_BORDER_DIRECT_B2B_AND_VOICE_SME_AUTOMATION".to_string(),
            target_products: vec![
                "PROD_01_91S03_DIRECT_B2B_EXCHANGE".to_string(),
                "PROD_02_VOICE_AI_BILLING_AND_INVENTORY_SAAS".to_string(),
            ],
            target_customer_persona: "MICRO_SMES_MANUFACTURERS_AND_LOCAL_MERCHANTS_UNDER_8S_OPS"
                .to_string(),
            competitors: vec![
                CompetitorBenchmark {
                    competitor_code: "LEGACY_B2B_AD_PORTALS".to_string(),
                    strengths_to_copy: vec![
                        "FAST_GLOBAL_RFQ_SCHEMA".to_string(),
                        "ESCROW_TRUST_RECEIPT".to_string(),
                    ],
                    weaknesses_to_diverge_and_attack: vec![
                        "PAY_TO_WIN_VIP_AD_RANKING".to_string(),
                        "SPAM_LISTING_FLOOD".to_string(),
                    ],
                },
                CompetitorBenchmark {
                    competitor_code: "LEGACY_ERP_POS_SUITES".to_string(),
                    strengths_to_copy: vec![
                        "EXCEL_POS_IMPORT_COMPATIBILITY".to_string(),
                        "TAX_AUDIT_COMPLIANCE_LEDGER".to_string(),
                    ],
                    weaknesses_to_diverge_and_attack: vec![
                        "45_SECOND_MANUAL_FORM_TYPING".to_string(),
                        "ISOLATED_INVENTORY_NOT_CONNECTED_TO_B2B_BUYERS".to_string(),
                    ],
                },
            ],
            copy_verified_standards: vec![
                "COPY_STD_ESCROW_AND_RFQ_CONTRACT_SCHEMA".to_string(),
                "COPY_STD_ZERO_FRICTION_EXCEL_POS_IMPORT".to_string(),
            ],
            diverge_contrarian_wedges: vec![
                "DIVERGE_WEDGE_ZERO_ADS_MERIT_ONLY_B2B_MATCHING".to_string(),
                "DIVERGE_WEDGE_8S_VOICE_INVOICE_AUTO_SYNC_TO_91S03".to_string(),
            ],
            forbidden_anti_goals: vec![
                "VIP_PAID_AD_RANKING".to_string(),
                "SPAM_COLD_MASS_POSTING".to_string(),
                "COMPLEX_MANUAL_ERP_FORMS".to_string(),
            ],
        }
    }

    /// Emit the compact `@GENESIS` machine bytecode header (~35-55 tokens) so the Server Model
    /// always plans with full awareness of Company Mission, Customers, Competitors, and Copy-vs-Diverge strategy.
    pub fn emit_genesis_bytecode(&self) -> String {
        let prods = self.target_products.join(",");
        let copy_stds = self.copy_verified_standards.join(",");
        let wedges = self.diverge_contrarian_wedges.join(",");
        let comp_names: Vec<&str> = self
            .competitors
            .iter()
            .map(|c| c.competitor_code.as_str())
            .collect();

        format!(
            "@GENESIS{{MISSION:{}|PRODS:[{}]|CUST:{}|COMP:[{}]|COPY:[{}]|DIVERGE:[{}]}}",
            self.company_mission_code,
            prods,
            self.target_customer_persona,
            comp_names.join(","),
            copy_stds,
            wedges
        )
    }

    /// Verify whether a proposed plan, feature, or draft mission aligns with the Company Genesis Charter.
    /// Rejects any task that touches `forbidden_anti_goals`.
    pub fn verify_alignment(&self, proposed_plan_or_task: &str) -> bool {
        let upper = proposed_plan_or_task.to_uppercase();
        for anti in &self.forbidden_anti_goals {
            if upper.contains(&anti.to_uppercase()) {
                return false;
            }
        }
        true
    }

    /// Synthesize a multi-stage Autonomous Product & Strategic Roadmap directly from the 5 Genesis Pillars.
    /// Even when the user gives `0` single tasks, `Vivy-OPC` generates its own high-impact work queue!
    pub fn synthesize_autonomous_company_roadmap(&self) -> Vec<String> {
        let mut roadmap = Vec::new();
        // 1. Core Product Foundation Epics
        for prod in &self.target_products {
            roadmap.push(format!("EPIC_BUILD_CORE_{}", prod));
        }
        // 2. Copy Verified Industry Standards (fast parity without reinventing the wheel)
        for std_item in &self.copy_verified_standards {
            roadmap.push(format!("EPIC_EMULATE_{}", std_item));
        }
        // 3. Diverge Contrarian Wedges (attacking competitor structural weaknesses)
        for wedge in &self.diverge_contrarian_wedges {
            roadmap.push(format!("EPIC_CONTRARIAN_{}", wedge));
        }
        roadmap
    }
}

/// Communication modality between the Owner (CEO) and the VPS Gateway.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayCommChannel {
    /// Instant Messaging (Telegram / Feishu / Zalo / Webchat Webhook)
    InstantMessage = 1,
    /// Real-Time Voice Call (SIP / WebRTC Voice Stream <-> Concise Executive Audio Brief)
    VoiceCallStream = 2,
}

/// Envelope for incoming/outgoing messages or voice calls on the VPS Gateway.
#[derive(Debug, Clone)]
pub struct VpsGatewayCommPacket {
    pub packet_id: u64,
    pub channel: GatewayCommChannel,
    pub caller_id: String,
    pub natural_language_utterance: String,
    pub compiled_goal_bytecode: String,
    pub spoken_or_text_reply: String,
}

/// Reason why the Perpetual Loop paused (ONLY allowed when Quota or Cost Ceiling is reached).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpetualLoopStopReason {
    ServicePlanTokenQuotaExhausted,
    SystemCostCeilingReached,
}

/// Strict Service Plan Quota & System Cost Ceiling Governor.
#[derive(Debug, Clone, Copy)]
pub struct BudgetAndQuotaGovernor {
    pub plan_token_quota_limit: u64,
    pub plan_tokens_consumed: u64,
    pub max_cost_micro_usd: u64,
    pub spent_cost_micro_usd: u64,
    pub cost_per_1k_tokens_micro_usd: u64,
}

impl BudgetAndQuotaGovernor {
    pub fn new(
        plan_token_quota_limit: u64,
        max_cost_micro_usd: u64,
        cost_per_1k_tokens_micro_usd: u64,
    ) -> Self {
        BudgetAndQuotaGovernor {
            plan_token_quota_limit,
            plan_tokens_consumed: 0,
            max_cost_micro_usd,
            spent_cost_micro_usd: 0,
            cost_per_1k_tokens_micro_usd,
        }
    }

    pub fn check_allowance(&self, estimated_next_tokens: u64) -> Result<(), PerpetualLoopStopReason> {
        if self.plan_tokens_consumed + estimated_next_tokens > self.plan_token_quota_limit {
            return Err(PerpetualLoopStopReason::ServicePlanTokenQuotaExhausted);
        }
        let next_cost = (estimated_next_tokens * self.cost_per_1k_tokens_micro_usd) / 1_000;
        if self.spent_cost_micro_usd + next_cost > self.max_cost_micro_usd {
            return Err(PerpetualLoopStopReason::SystemCostCeilingReached);
        }
        Ok(())
    }

    pub fn record_consumption(&mut self, tokens_used: u64) {
        self.plan_tokens_consumed = self.plan_tokens_consumed.saturating_add(tokens_used);
        let cost = (tokens_used * self.cost_per_1k_tokens_micro_usd) / 1_000;
        self.spent_cost_micro_usd = self.spent_cost_micro_usd.saturating_add(cost);
    }

    pub fn remaining_tokens(&self) -> u64 {
        self.plan_token_quota_limit
            .saturating_sub(self.plan_tokens_consumed)
    }
}

/// The 5-Tier Autonomous Drive Cascade (Zero-Idle State Machine).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpetualAutonomousPhase {
    Tier1ProjectTaskChain = 1,
    Tier2ContinuousOptimization = 2,
    Tier3NewProductAndComparison = 3,
    Tier4DreamingAndReskilling = 4,
    Tier5DraftMissionSynthesis = 5,
}

impl PerpetualAutonomousPhase {
    pub fn code(&self) -> &'static str {
        match self {
            PerpetualAutonomousPhase::Tier1ProjectTaskChain => "T1_PROJECT_TASK_CHAIN",
            PerpetualAutonomousPhase::Tier2ContinuousOptimization => "T2_CONTINUOUS_OPTIMIZE",
            PerpetualAutonomousPhase::Tier3NewProductAndComparison => "T3_NEW_PROD_AB_COMPARE",
            PerpetualAutonomousPhase::Tier4DreamingAndReskilling => "T4_DREAMING_RESKILL",
            PerpetualAutonomousPhase::Tier5DraftMissionSynthesis => "T5_DRAFT_MISSION_SYNTH",
        }
    }
}

/// A Proactive Draft Mission synthesized during Tier 5 for the Owner to review via Voice/Text.
#[derive(Debug, Clone)]
pub struct DraftMissionBlueprint {
    pub draft_id: u64,
    pub title_code: String,
    pub strategy_kind: &'static str, // "COPY_PARITY" or "DIVERGE_WEDGE"
    pub assigned_profile_code: String,
    /// Luôn [`crate::organs::SCORE_UNMEASURED_BP`]: chưa có phép so sánh nào nên lợi ích chưa đo.
    pub comparative_gain_bp: u16,
    pub ready_in_worktree: String,
}

/// Record of a single autonomous cycle stepped on the VPS, signed off by the Endogenous Tribunal.
/// `simulated == true` means no model was called and no real work was done: the cycle must
/// never be counted as a pass or raise any profile score.
#[derive(Debug, Clone)]
pub struct AutonomousCycleReceipt {
    pub cycle_index: u32,
    pub phase: PerpetualAutonomousPhase,
    pub active_profile_code: String,
    pub reviewed_by_critic_code: String,
    pub tribunal_quality_score_bp: u16,
    pub wire_tokens_used: u64,
    pub artifact_hash: u64,
    pub simulated: bool,
}

/// Autonomous VPS Controller managing the Day-0 Genesis Charter, Zero-Idle Perpetual Loop,
/// Endogenous Proactive Quality Tribunal, Multi-Modal Gateway, and Draft Mission Incubator.
#[derive(Debug, Clone)]
pub struct PerpetualVpsOrganism {
    pub vps_node_id: String,
    pub genesis_charter: CompanyGenesisCharter,
    pub governor: BudgetAndQuotaGovernor,
    pub tribunal_engine: crate::security::EndogenousTribunalEngine,
    pub pending_project_tasks: Vec<String>,
    pub optimization_candidates_remaining: usize,
    pub uncompared_product_prototypes: usize,
    pub needs_dreaming_and_reskill: bool,
    pub synthesized_draft_missions: Vec<DraftMissionBlueprint>,
    pub rejected_misaligned_proposals: usize,
    pub cycle_ledger: Vec<AutonomousCycleReceipt>,
}

impl PerpetualVpsOrganism {
    pub fn new(
        vps_node_id: &str,
        governor: BudgetAndQuotaGovernor,
        initial_tasks: Vec<String>,
    ) -> Self {
        Self::new_with_genesis(
            vps_node_id,
            CompanyGenesisCharter::default_91s_ecosystem_charter(),
            governor,
            initial_tasks,
        )
    }

    /// Initialize `Vivy-OPC` with a Day-0 `CompanyGenesisCharter`.
    /// If `initial_tasks` is empty (`0` tasks from user), `Vivy-OPC` immediately self-generates
    /// its strategic roadmap from the 5 Genesis Pillars!
    pub fn new_with_genesis(
        vps_node_id: &str,
        genesis_charter: CompanyGenesisCharter,
        governor: BudgetAndQuotaGovernor,
        initial_tasks: Vec<String>,
    ) -> Self {
        let tasks = if initial_tasks.is_empty() {
            genesis_charter.synthesize_autonomous_company_roadmap()
        } else {
            initial_tasks
        };

        PerpetualVpsOrganism {
            vps_node_id: vps_node_id.to_string(),
            genesis_charter,
            governor,
            tribunal_engine: crate::security::EndogenousTribunalEngine::new(),
            pending_project_tasks: tasks,
            optimization_candidates_remaining: 2,
            uncompared_product_prototypes: 2,
            needs_dreaming_and_reskill: true,
            synthesized_draft_missions: Vec::new(),
            rejected_misaligned_proposals: 0,
            cycle_ledger: Vec::new(),
        }
    }

    /// Propose a new task or product plan; only admitted if it passes the `Genesis Alignment Gate`.
    pub fn propose_strategic_plan(&mut self, proposed_goal_code: &str) -> bool {
        if !self.genesis_charter.verify_alignment(proposed_goal_code) {
            self.rejected_misaligned_proposals += 1;
            return false;
        }
        self.pending_project_tasks.push(proposed_goal_code.to_string());
        true
    }

    pub fn handle_gateway_comm(
        &mut self,
        channel: GatewayCommChannel,
        caller_id: &str,
        utterance: &str,
    ) -> VpsGatewayCommPacket {
        let packet_id = fnv1a_64(utterance.as_bytes()) ^ (self.cycle_ledger.len() as u64);
        let goal_code = format!(
            "GW_{}_{:04X}",
            match channel {
                GatewayCommChannel::InstantMessage => "MSG",
                GatewayCommChannel::VoiceCallStream => "VOICE",
            },
            packet_id & 0xFFFF
        );
        self.pending_project_tasks.push(goal_code.clone());
        self.optimization_candidates_remaining += 1;
        self.needs_dreaming_and_reskill = true;

        let reply = match channel {
            GatewayCommChannel::InstantMessage => format!(
                "[Vivy-OPC VPS {}] Da nhan lenh tin nhan -> Ma hoa thanh {} (Hang doi: {} task, Ngan sach con: {} tokens, Nhap san sang: {}).",
                self.vps_node_id,
                goal_code,
                self.pending_project_tasks.len(),
                self.governor.remaining_tokens(),
                self.synthesized_draft_missions.len()
            ),
            GatewayCommChannel::VoiceCallStream => format!(
                "[Vivy-OPC Voice Brief] Chao chu so huu, VPS {} dang chay lien tuc theo Kim Chi Nam {}. Da nap muc tieu {} vao uu tien so 1. Hien co {} tuyen nhiem vu nhap va san pham moi da doi chieu xong.",
                self.vps_node_id,
                self.genesis_charter.company_mission_code,
                goal_code,
                self.synthesized_draft_missions.len()
            ),
        };

        VpsGatewayCommPacket {
            packet_id,
            channel,
            caller_id: caller_id.to_string(),
            natural_language_utterance: utterance.to_string(),
            compiled_goal_bytecode: format!("@OP:ENQUEUE_URGENT | @GOAL:{}", goal_code),
            spoken_or_text_reply: reply,
        }
    }

    pub fn select_next_autonomous_phase(&self) -> (PerpetualAutonomousPhase, DivisionId) {
        if !self.pending_project_tasks.is_empty() {
            (
                PerpetualAutonomousPhase::Tier1ProjectTaskChain,
                DivisionId::CoreEngineeringAndSystems,
            )
        } else if self.optimization_candidates_remaining > 0 {
            (
                PerpetualAutonomousPhase::Tier2ContinuousOptimization,
                DivisionId::TribunalQaAndCyberSecurity,
            )
        } else if self.uncompared_product_prototypes > 0 {
            (
                PerpetualAutonomousPhase::Tier3NewProductAndComparison,
                DivisionId::ExecutiveAndProductCore,
            )
        } else if self.needs_dreaming_and_reskill {
            (
                PerpetualAutonomousPhase::Tier4DreamingAndReskilling,
                DivisionId::FoundryAndToolEvolution,
            )
        } else {
            (
                PerpetualAutonomousPhase::Tier5DraftMissionSynthesis,
                DivisionId::DataQuantAndSmeOperations,
            )
        }
    }

    pub fn run_perpetual_autonomous_loop(
        &mut self,
        mem: &mut EndogenousSuperMemory,
    ) -> PerpetualLoopStopReason {
        loop {
            if let Err(stop_reason) = self.step_autonomous_cycle(mem) {
                return stop_reason;
            }
        }
    }

    #[allow(unknown_lints, clippy::manual_is_multiple_of)]
    pub fn step_autonomous_cycle(
        &mut self,
        mem: &mut EndogenousSuperMemory,
    ) -> Result<AutonomousCycleReceipt, PerpetualLoopStopReason> {
        let cycle_idx: u32 = (self.cycle_ledger.len() as u32) + 1;
        let (phase, division) = self.select_next_autonomous_phase();
        let prof_slot = mem
            .deref_best_profile(division)
            .copied()
            .unwrap_or_else(|| mem.profiles[0]);
        let prof_code = unpack_tag(&prof_slot.code_tag);

        let frame = mem.emit_cognitive_bytecode_frame(phase.code(), 1, 1, &prof_slot);
        let wire_tokens = ((frame.len() / 4) as u64).max(120);

        self.governor.check_allowance(wire_tokens)?;
        self.governor.record_consumption(wire_tokens);

        match phase {
            PerpetualAutonomousPhase::Tier1ProjectTaskChain => {
                // Simulation only: no model call, no verified result. Never record a pass
                // or touch the profile score here (audit A6 / A3).
                let _simulated_task = self.pending_project_tasks.remove(0);
            }
            PerpetualAutonomousPhase::Tier2ContinuousOptimization => {
                // Simulation only: no score update (see Tier 1).
                self.optimization_candidates_remaining =
                    self.optimization_candidates_remaining.saturating_sub(1);
            }
            PerpetualAutonomousPhase::Tier3NewProductAndComparison => {
                self.uncompared_product_prototypes =
                    self.uncompared_product_prototypes.saturating_sub(1);
                self.needs_dreaming_and_reskill = true;
            }
            PerpetualAutonomousPhase::Tier4DreamingAndReskilling => {
                let _ = mem.run_skill_fusion_and_pruning();
                let _ = mem.rewrite_high_friction_tools();
                self.needs_dreaming_and_reskill = false;
            }
            PerpetualAutonomousPhase::Tier5DraftMissionSynthesis => {
                let draft_num = self.synthesized_draft_missions.len() + 1;
                let (strategy_kind, wedge_ref) = if draft_num % 2 == 1 {
                    let w = self
                        .genesis_charter
                        .diverge_contrarian_wedges
                        .get(draft_num % self.genesis_charter.diverge_contrarian_wedges.len().max(1))
                        .cloned()
                        .unwrap_or_else(|| "CONTRARIAN_WEDGE".to_string());
                    ("DIVERGE_WEDGE", w)
                } else {
                    let s = self
                        .genesis_charter
                        .copy_verified_standards
                        .get(draft_num % self.genesis_charter.copy_verified_standards.len().max(1))
                        .cloned()
                        .unwrap_or_else(|| "COPY_STANDARD".to_string());
                    ("COPY_PARITY", s)
                };

                let title = format!("DRAFT_#{:02}_{}", draft_num, wedge_ref);
                let draft_id = fnv1a_64(title.as_bytes());
                // Singleton Shared Sandbox rule: never spawn `worktrees/draft_mission_XX` folders per cycle!
                let worktree_rel = "worktrees/singleton_sandbox".to_string();
                // Chưa có phép so sánh nào: lợi ích chưa đo (đã gỡ số sinh theo thứ tự bản nháp).
                let gain_bp = crate::organs::SCORE_UNMEASURED_BP;
                let _ = std::fs::create_dir_all(&worktree_rel);
                let blueprint_file = format!("{}/MISSION_BLUEPRINT.md", worktree_rel);
                let blueprint_body = format!(
                    "# Vivy-OPC Autonomous Draft Mission #{:02}\n- **Draft ID:** `0x{:016X}`\n- **Title:** `{}`\n- **Strategy:** `{}`\n- **Assigned Profile:** `{}`\n- **Comparative Gain:** chưa đo (mô phỏng, không có phép so sánh)\n- **Bytecode Frame:**\n```text\n{}\n```\n",
                    draft_num,
                    draft_id,
                    title,
                    strategy_kind,
                    prof_code,
                    frame
                );
                let _ = std::fs::write(&blueprint_file, blueprint_body);

                self.synthesized_draft_missions.push(DraftMissionBlueprint {
                    draft_id,
                    title_code: title,
                    strategy_kind,
                    assigned_profile_code: prof_code.clone(),
                    comparative_gain_bp: gain_bp,
                    ready_in_worktree: worktree_rel,
                });
                if draft_num % 2 == 0 {
                    self.optimization_candidates_remaining = 1;
                    self.uncompared_product_prototypes = 1;
                }
            }
        }

        let stage_gate = match phase {
            PerpetualAutonomousPhase::Tier1ProjectTaskChain => {
                crate::security::ProactiveStageGate::Stage2ProcessAndCodeStatic
            }
            PerpetualAutonomousPhase::Tier2ContinuousOptimization => {
                crate::security::ProactiveStageGate::Stage2ProcessAndCodeStatic
            }
            PerpetualAutonomousPhase::Tier3NewProductAndComparison => {
                crate::security::ProactiveStageGate::Stage3ProductDeliverable
            }
            PerpetualAutonomousPhase::Tier4DreamingAndReskilling => {
                crate::security::ProactiveStageGate::Stage4NewWorkflowEvolution
            }
            PerpetualAutonomousPhase::Tier5DraftMissionSynthesis => {
                crate::security::ProactiveStageGate::Stage1PlanAndCharter
            }
        };

        // The frame under review is simulated, so its verdict must not count as a real pass.
        let (passed_before, blocked_before, reviewed_before) = (
            self.tribunal_engine.total_passed,
            self.tribunal_engine.total_blocked,
            self.tribunal_engine.total_stages_reviewed,
        );
        let tribunal_receipt = self.tribunal_engine.review_stage_proactively(
            mem,
            division,
            stage_gate,
            prof_slot.slot_id,
            &frame,
            1,
        );
        self.tribunal_engine.total_passed = passed_before;
        self.tribunal_engine.total_blocked = blocked_before;
        self.tribunal_engine.total_stages_reviewed = reviewed_before;

        let artifact_hash =
            fnv1a_64(frame.as_bytes()) ^ tribunal_receipt.receipt_hash ^ (cycle_idx as u64);
        let receipt = AutonomousCycleReceipt {
            cycle_index: cycle_idx,
            phase,
            active_profile_code: prof_code,
            reviewed_by_critic_code: tribunal_receipt.critic_profile_code,
            tribunal_quality_score_bp: tribunal_receipt.quality_score_bp,
            wire_tokens_used: wire_tokens,
            artifact_hash,
            // Every cycle of this loop is a simulation: no model is called.
            simulated: true,
        };
        self.cycle_ledger.push(receipt.clone());
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distill_vendor_repos_into_db1;
    use std::path::PathBuf;

    #[test]
    fn test_perpetual_vps_never_idles_and_cascades_all_5_tiers_until_budget_limit() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        let governor = BudgetAndQuotaGovernor::new(1_800, 5_000_000, 1_000);
        let initial_tasks = vec![
            "BUILD_91S03_CORE".to_string(),
            "BUILD_SAAS_VOICE_SYNC".to_string(),
        ];

        let mut vps =
            PerpetualVpsOrganism::new("vps-sg-01.vivy-opc.internal", governor, initial_tasks);

        let voice_pkt = vps.handle_gateway_comm(
            GatewayCommChannel::VoiceCallStream,
            "Owner_CEO",
            "Trien khai xong 2 task chinh thi toi uu hoa, lam san pham moi doi chieu, dreaming va dung nhiem vu nhap nhe",
        );
        assert!(voice_pkt.spoken_or_text_reply.contains("Vivy-OPC Voice Brief"));
        assert_eq!(vps.pending_project_tasks.len(), 3);

        let stop_reason = vps.run_perpetual_autonomous_loop(&mut mem);
        assert_eq!(
            stop_reason,
            PerpetualLoopStopReason::ServicePlanTokenQuotaExhausted
        );

        assert!(vps.pending_project_tasks.is_empty());
        assert!(vps.cycle_ledger.len() >= 10);

        let visited_t1 = vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier1ProjectTaskChain);
        let visited_t2 = vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier2ContinuousOptimization);
        let visited_t3 = vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier3NewProductAndComparison);
        let visited_t4 = vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier4DreamingAndReskilling);
        let visited_t5 = vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier5DraftMissionSynthesis);

        assert!(visited_t1 && visited_t2 && visited_t3 && visited_t4 && visited_t5);
        assert!(!vps.synthesized_draft_missions.is_empty());
        // P4.3: no comparison was run, so the draft gain stays unmeasured.
        assert!(vps
            .synthesized_draft_missions
            .iter()
            .all(|d| d.comparative_gain_bp == crate::organs::SCORE_UNMEASURED_BP));
    }

    #[test]
    fn test_perpetual_vps_stops_immediately_on_system_cost_ceiling() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        let governor = BudgetAndQuotaGovernor::new(1_000_000, 500, 1_000);
        let mut vps =
            PerpetualVpsOrganism::new("vps-cost-gated", governor, vec!["TASK_1".to_string()]);

        let stop_reason = vps.run_perpetual_autonomous_loop(&mut mem);
        assert_eq!(stop_reason, PerpetualLoopStopReason::SystemCostCeilingReached);
        assert!(vps.governor.spent_cost_micro_usd <= vps.governor.max_cost_micro_usd);
    }

    #[test]
    fn test_simulated_cycles_record_no_pass_and_no_score_change() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        let snapshot = |m: &EndogenousSuperMemory| -> Vec<(u16, u16, u16, u16, u16, u16)> {
            m.profiles
                .iter()
                .map(|p| (p.slot_id, p.eps_bp, p.fpy_bp, p.drp_bp, p.tei_bp, p.tea_bp))
                .collect()
        };
        let before = snapshot(&mem);

        let governor = BudgetAndQuotaGovernor::new(2_200, 10_000_000, 1_000);
        let mut vps = PerpetualVpsOrganism::new(
            "vps-simulation-only",
            governor,
            vec!["TASK_A".to_string(), "TASK_B".to_string()],
        );
        let stop_reason = vps.run_perpetual_autonomous_loop(&mut mem);
        assert_eq!(stop_reason, PerpetualLoopStopReason::ServicePlanTokenQuotaExhausted);

        // Cycles did step (Tier 1 and Tier 2 included) ...
        assert!(!vps.cycle_ledger.is_empty());
        assert!(vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier1ProjectTaskChain));
        assert!(vps
            .cycle_ledger
            .iter()
            .any(|c| c.phase == PerpetualAutonomousPhase::Tier2ContinuousOptimization));
        // ... but every one is labelled a simulation ...
        assert!(vps.cycle_ledger.iter().all(|c| c.simulated));
        // ... none is counted as a tribunal pass ...
        assert_eq!(vps.tribunal_engine.total_passed, 0);
        assert_eq!(vps.tribunal_engine.total_stages_reviewed, 0);
        // ... and no profile score moved.
        assert_eq!(snapshot(&mem), before, "simulated cycles must not change any score");
    }

    #[test]
    fn test_day0_company_genesis_self_synthesizes_roadmap_with_zero_user_tasks_and_blocks_anti_goals()
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let genesis_bc = charter.emit_genesis_bytecode();
        assert!(genesis_bc.contains("@GENESIS{MISSION:"));
        assert!(genesis_bc.contains("COPY:["));
        assert!(genesis_bc.contains("DIVERGE:["));

        // Initialize VPS with ZERO single tasks from the user (`vec![]`)!
        let governor = BudgetAndQuotaGovernor::new(2_400, 5_000_000, 1_000);
        let mut vps =
            PerpetualVpsOrganism::new_with_genesis("vps-genesis-01", charter, governor, vec![]);

        // Must have self-synthesized 6 strategic Epics from the 5 Genesis Pillars!
        assert_eq!(
            vps.pending_project_tasks.len(),
            6,
            "Vivy-OPC must self-generate its own product & strategy roadmap from Day-0 Genesis Charter"
        );

        // Verify Genesis Alignment Gate blocks anti-goals (e.g., trying to add VIP Paid Ad Ranking)
        let allowed_bad = vps.propose_strategic_plan("ADD_VIP_PAID_AD_RANKING_TO_91S03");
        assert!(!allowed_bad, "Must block proposal violating Genesis Anti-Goals");
        assert_eq!(vps.rejected_misaligned_proposals, 1);

        let allowed_good =
            vps.propose_strategic_plan("OPTIMIZE_8S_VOICE_BILLING_LATENCY_FOR_MICRO_SMES");
        assert!(allowed_good, "Must accept proposal aligned with Genesis Charter");

        // Run autonomous loop and verify it executes all self-generated epics + drafts
        let stop = vps.run_perpetual_autonomous_loop(&mut mem);
        assert_eq!(stop, PerpetualLoopStopReason::ServicePlanTokenQuotaExhausted);
        assert!(vps.pending_project_tasks.is_empty());
        assert!(!vps.synthesized_draft_missions.is_empty());
        assert!(
            vps.synthesized_draft_missions
                .iter()
                .any(|d| d.strategy_kind == "DIVERGE_WEDGE" || d.strategy_kind == "COPY_PARITY")
        );
    }
}
