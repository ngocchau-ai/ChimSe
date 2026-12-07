//! Vivy OPC Desktop v0.2: chat o trung tam (kieu Claude) + bang dieu khien tab (kieu DSH),
//! du lieu that tu daemon `vivy-opc-foundry --daemon` (mac dinh 127.0.0.1:3000).
//!
//! Cau hinh qua bien moi truong:
//! - `VIVY_OPC_ROOT` (mac dinh `.`): doc khoa `config\admin_token.secret`
//! - `VIVY_OPC_ADDR` (mac dinh `127.0.0.1:3000`)
#![windows_subsystem = "windows"]

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, RichText};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------- Du lieu tu API ----------------

#[derive(Deserialize, Clone)]
struct TaskDto {
    id: i64,
    title: String,
    status: String,
    due: Option<String>,
    ticket_id: Option<String>,
}

#[derive(Deserialize, Clone)]
struct PlanDto {
    id: i64,
    title: String,
    tasks: Vec<TaskDto>,
}

#[derive(Deserialize, Clone)]
struct GoalDto {
    id: i64,
    title: String,
    deadline: Option<String>,
    plans: Vec<PlanDto>,
}

impl GoalDto {
    fn tasks(&self) -> impl Iterator<Item = &TaskDto> {
        self.plans.iter().flat_map(|p| p.tasks.iter())
    }
}

#[derive(Deserialize, Clone)]
struct TicketDto {
    id: String,
    title: String,
    ended: Option<serde_json::Value>,
}

// ---------------- HTTP toi daemon (std, khong them runtime) ----------------

const SHORT: Duration = Duration::from_secs(15);
const CHAT_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone)]
struct Api {
    addr: String,
    token: String,
}

impl Api {
    fn load() -> (Self, Option<String>) {
        let root = std::env::var("VIVY_OPC_ROOT").unwrap_or_else(|_| ".".into());
        let addr = std::env::var("VIVY_OPC_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into());
        let p = std::path::Path::new(&root).join("config").join("admin_token.secret");
        match std::fs::read_to_string(&p) {
            Ok(t) => (Api { addr, token: t.trim().to_string() }, None),
            Err(e) => (Api { addr, token: String::new() }, Some(format!("Không đọc được khóa {}: {e}", p.display()))),
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<&serde_json::Value>, timeout: Duration) -> Result<serde_json::Value, String> {
        let sa = self
            .addr
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or_else(|| format!("Địa chỉ không hợp lệ: {}", self.addr))?;
        let mut s = TcpStream::connect_timeout(&sa, Duration::from_secs(2))
            .map_err(|e| format!("Không kết nối được Vivy OPC daemon ({}): {e}", self.addr))?;
        let _ = s.set_read_timeout(Some(timeout));
        let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
        let b = body.map(|v| v.to_string()).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
            self.addr,
            self.token,
            b.len()
        );
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).map_err(|e| format!("Lỗi đọc phản hồi: {e}"))?;
        let text = String::from_utf8_lossy(&buf);
        let (head, body) = text.split_once("\r\n\r\n").ok_or("Phản hồi HTTP không hợp lệ")?;
        let code: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let v: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
        if code == 401 {
            return Err("Sai khóa quản trị (401). Kiểm tra config\\admin_token.secret".into());
        }
        if !(200..300).contains(&code) {
            return Err(v.get("error").and_then(|e| e.as_str()).map(String::from).unwrap_or(format!("HTTP {code}")));
        }
        Ok(v)
    }

    fn post(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
        self.call("POST", path, Some(&body), SHORT)
    }

    fn new_id(&self, path: &str, body: serde_json::Value) -> Result<i64, String> {
        self.post(path, body)?.get("id").and_then(|x| x.as_i64()).ok_or_else(|| "API không trả id".to_string())
    }

    fn tree(&self) -> Result<Vec<GoalDto>, String> {
        let v = self.call("GET", "/api/v1/opc/tree", None, SHORT)?;
        serde_json::from_value(v.get("goals").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())
    }

    fn policy(&self) -> Result<PolicyView, String> {
        PolicyView::from_json(&self.call("GET", "/api/v1/brain/policy", None, SHORT)?)
    }

    /// Save the provider order and on/off switches; the server answers with the new state.
    fn save_policy(&self, rows: &[ProviderRow]) -> Result<PolicyView, String> {
        let order: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| json!({"provider_id": r.provider_id, "enabled": r.enabled}))
            .collect();
        let v = self.post("/api/v1/brain/policy", json!({"provider_order": order}))?;
        PolicyView::from_json(&v)
    }

    fn tickets(&self) -> Result<Vec<TicketDto>, String> {
        let v = self.call("GET", "/api/v1/dsh/tickets", None, SHORT)?;
        serde_json::from_value(v.get("tickets").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())
    }
}

/// One provider row of `GET /api/v1/brain/policy` (no keys).
#[derive(Clone, serde::Deserialize)]
struct ProviderRow {
    provider_id: String,
    enabled: bool,
    #[serde(default)]
    model_name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    closed_until: Option<u64>,
}

struct PolicyView {
    providers: Vec<ProviderRow>,
    active_api: Option<String>,
    now_unix: u64,
}

impl PolicyView {
    fn from_json(v: &serde_json::Value) -> Result<Self, String> {
        Ok(PolicyView {
            providers: serde_json::from_value(v.get("providers").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?,
            active_api: v.get("active_api_provider").and_then(|x| x.as_str()).map(String::from),
            now_unix: v.get("now_unix").and_then(|x| x.as_u64()).unwrap_or(0),
        })
    }
}

enum Done {
    Tree(Result<Vec<GoalDto>, String>),
    Chat(Result<String, String>),
    Info(Result<String, String>),
    Tickets(Result<Vec<TicketDto>, String>),
    Policy(Result<PolicyView, String>),
}

enum Action {
    Status(i64, &'static str),
    AddGoal(String, Option<String>),
    AddPlan(i64, String),
    AddTask(i64, String, Option<String>),
}

// ---------------- Trang thai UI ----------------

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    Goals,
    Tasks,
    Agents,
    Playbooks,
    Settings,
}

const TABS: [(Tab, &str); 6] = [
    (Tab::Overview, "Tổng quan"),
    (Tab::Goals, "Mục tiêu"),
    (Tab::Tasks, "Nhiệm vụ"),
    (Tab::Agents, "Agent"),
    (Tab::Playbooks, "Playbooks"),
    (Tab::Settings, "Cài đặt"),
];

struct Msg {
    me: bool,
    text: String,
    pending: bool,
}

struct Chat {
    title: String,
    msgs: Vec<Msg>,
}

struct App {
    api: Api,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    goals: Vec<GoalDto>,
    tickets: Vec<TicketDto>,
    /// Settings tab: provider order as last loaded or edited (unsaved while `policy_dirty`).
    policy: Option<PolicyView>,
    policy_dirty: bool,
    online: Option<bool>,
    error: Option<String>,
    last_refresh: Instant,
    today: String,

    chats: Vec<Chat>,
    active: usize,
    input: String,
    mode_agent: bool,
    /// Brain the owner picked for tasks handed to the agent: "api" | "vivy" (none = ask).
    agent_brain: Option<&'static str>,
    attach_goal: Option<usize>,
    search: String,

    panel_open: bool,
    tab: Tab,
    inputs: HashMap<String, String>,
    task_plan: Option<i64>,
    maximized_once: bool,
}

const ACCENT: Color32 = Color32::from_rgb(214, 120, 80);
const BLUE: Color32 = Color32::from_rgb(70, 130, 230);
const GREEN: Color32 = Color32::from_rgb(40, 160, 105);
const AMBER: Color32 = Color32::from_rgb(210, 150, 50);
const RED: Color32 = Color32::from_rgb(215, 75, 70);
const GRAY: Color32 = Color32::from_rgb(130, 138, 150);
const CHAT_W: f32 = 760.0;

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let (api, err) = Api::load();
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            api,
            tx,
            rx,
            goals: Vec::new(),
            tickets: Vec::new(),
            policy: None,
            policy_dirty: false,
            online: None,
            error: err,
            last_refresh: Instant::now(),
            today: today(),
            chats: vec![Chat { title: String::new(), msgs: Vec::new() }],
            active: 0,
            input: String::new(),
            mode_agent: false,
            agent_brain: None,
            attach_goal: None,
            search: String::new(),
            panel_open: false,
            tab: Tab::Overview,
            inputs: HashMap::new(),
            task_plan: None,
            maximized_once: false,
        };
        app.refresh(&cc.egui_ctx);
        app
    }

    // ---------- Viec nen ----------

    fn spawn(&self, ctx: &egui::Context, f: impl FnOnce(&Api, &mpsc::Sender<Done>) + Send + 'static) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            f(&api, &tx);
            ctx.request_repaint();
        });
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.last_refresh = Instant::now();
        self.today = today();
        self.spawn(ctx, |api, tx| {
            let _ = tx.send(Done::Tree(api.tree()));
        });
    }

    fn load_policy(&self, ctx: &egui::Context) {
        self.spawn(ctx, |api, tx| {
            let _ = tx.send(Done::Policy(api.policy()));
        });
    }

    fn load_tickets(&self, ctx: &egui::Context) {
        self.spawn(ctx, |api, tx| {
            let _ = tx.send(Done::Tickets(api.tickets()));
        });
    }

    fn apply(&mut self, ctx: &egui::Context, acts: Vec<Action>) {
        for a in acts {
            let (path, body) = match a {
                Action::Status(id, s) => {
                    // cap nhat ngay tren UI, server xac nhan sau
                    for t in self.goals.iter_mut().flat_map(|g| g.plans.iter_mut()).flat_map(|p| p.tasks.iter_mut()) {
                        if t.id == id {
                            t.status = s.to_string();
                        }
                    }
                    ("/api/v1/opc/tasks/status", json!({"id": id, "status": s}))
                }
                Action::AddGoal(t, d) => ("/api/v1/opc/goals", json!({"title": t, "deadline": d})),
                Action::AddPlan(g, t) => ("/api/v1/opc/plans", json!({"goal_id": g, "title": t})),
                Action::AddTask(p, t, d) => ("/api/v1/opc/tasks", json!({"plan_id": p, "title": t, "due": d})),
            };
            self.spawn(ctx, move |api, tx| {
                if let Err(e) = api.post(path, body) {
                    let _ = tx.send(Done::Info(Err(e)));
                }
                let _ = tx.send(Done::Tree(api.tree()));
            });
        }
    }

    fn poll(&mut self) {
        while let Ok(d) = self.rx.try_recv() {
            match d {
                Done::Tree(Ok(g)) => {
                    self.goals = g;
                    self.online = Some(true);
                    if self.error.as_deref().is_some_and(|e| e.contains("kết nối")) {
                        self.error = None;
                    }
                }
                Done::Tree(Err(e)) => {
                    self.online = Some(false);
                    self.error = Some(e);
                }
                Done::Chat(r) => {
                    if let Some(m) = self.chats.iter_mut().flat_map(|c| c.msgs.iter_mut()).find(|m| m.pending) {
                        m.pending = false;
                        m.text = match r {
                            Ok(t) if t.trim().is_empty() => "(Vivy không trả lời nội dung)".into(),
                            Ok(t) => t,
                            Err(e) => format!("Lỗi: {e}"),
                        };
                    }
                }
                Done::Info(Ok(t)) => self.chats[self.active].msgs.push(Msg { me: false, text: t, pending: false }),
                Done::Info(Err(e)) => self.error = Some(e),
                Done::Tickets(Ok(t)) => self.tickets = t,
                Done::Tickets(Err(e)) => self.error = Some(e),
                Done::Policy(Ok(p)) => {
                    self.policy = Some(p);
                    self.policy_dirty = false;
                }
                Done::Policy(Err(e)) => self.error = Some(e),
            }
        }
    }

    // ---------- Chat ----------

    fn goal_context(&self, gi: usize) -> String {
        let g = &self.goals[gi];
        let mut s = format!("[Bối cảnh mục tiêu: {}", g.title);
        if let Some(d) = &g.deadline {
            s += &format!(", hạn {d}");
        }
        for p in &g.plans {
            s += &format!("; kế hoạch {}:", p.title);
            for t in &p.tasks {
                s += &format!(" {} ({})", t.title, t.status);
            }
        }
        s + "]\n"
    }

    fn send(&mut self, ctx: &egui::Context, text: String) {
        if self.mode_agent && self.agent_brain.is_none() {
            // The owner picks the brain per task; ask instead of guessing.
            self.error = Some("Anh chọn não cho việc này trước: Não API hoặc Não Vivy (cạnh nút Giao việc cho agent).".into());
            self.input = text;
            return;
        }
        let brain = self.agent_brain.unwrap_or("api");
        let chat = &mut self.chats[self.active];
        if chat.title.is_empty() {
            chat.title = short(&text, 30);
        }
        chat.msgs.push(Msg { me: true, text: text.clone(), pending: false });

        if self.mode_agent {
            let gi = self.attach_goal.or(if self.goals.is_empty() { None } else { Some(0) });
            let goal = gi.map(|i| (self.goals[i].id, self.goals[i].plans.first().map(|p| p.id)));
            self.panel_open = true;
            self.tab = Tab::Agents;
            self.spawn(ctx, move |api, tx| {
                let r = (|| -> Result<String, String> {
                    let gid = match goal {
                        Some((g, _)) => g,
                        None => api.new_id("/api/v1/opc/goals", json!({"title": "Việc lẻ"}))?,
                    };
                    let pid = match goal.and_then(|g| g.1) {
                        Some(p) => p,
                        None => api.new_id("/api/v1/opc/plans", json!({"goal_id": gid, "title": "Việc giao agent"}))?,
                    };
                    let tid = api.new_id("/api/v1/opc/tasks", json!({"plan_id": pid, "title": text}))?;
                    let r = api.post("/api/v1/opc/assign", json!({"task_id": tid, "brain": brain}))?;
                    Ok(format!(
                        "Đã giao cho agent (não {}), ticket {}. Theo dõi ở tab Agent.",
                        if brain == "vivy" { "Vivy" } else { "API" },
                        r.get("ticket_id").and_then(|x| x.as_str()).unwrap_or("?")
                    ))
                })();
                let _ = tx.send(Done::Info(r));
                let _ = tx.send(Done::Tree(api.tree()));
                let _ = tx.send(Done::Tickets(api.tickets()));
            });
        } else {
            let message = match self.attach_goal {
                Some(gi) if gi < self.goals.len() => format!("{}{}", self.goal_context(gi), text),
                _ => text,
            };
            self.chats[self.active].msgs.push(Msg { me: false, text: String::new(), pending: true });
            self.spawn(ctx, move |api, tx| {
                let r = api.call("POST", "/api/v1/chat", Some(&json!({"message": message})), CHAT_TIMEOUT).and_then(|v| {
                    match v.get("status").and_then(|s| s.as_str()) {
                        // A stop at the token cap or a provider error still carries the explanation in `vivy_reply`.
                        Some("ok" | "token_budget_exceeded" | "upstream_error") => {
                            Ok(v.get("vivy_reply").and_then(|s| s.as_str()).unwrap_or("").to_string())
                        }
                        Some(s) => Err(format!("Vivy đang bận ({s}), anh thử lại sau ít phút")),
                        None => Err("Phản hồi không hợp lệ".into()),
                    }
                });
                let _ = tx.send(Done::Chat(r));
            });
        }
    }

    // ---------- Sidebar trai ----------

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        ui.label(RichText::new("Vivy OPC").size(19.0).strong());
        ui.add_space(12.0);
        let new_chat = egui::Button::new(RichText::new("+  Cuộc trò chuyện mới").size(14.5)).rounding(8.0);
        if ui.add_sized([ui.available_width(), 34.0], new_chat).clicked() {
            if !self.chats[self.active].msgs.is_empty() {
                self.chats.insert(0, Chat { title: String::new(), msgs: Vec::new() });
            }
            self.active = 0;
        }
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Tìm cuộc trò chuyện…").desired_width(f32::INFINITY));

        ui.add_space(14.0);
        ui.label(RichText::new("BẢNG ĐIỀU KHIỂN").weak().small());
        let open_tasks = self.goals.iter().flat_map(|g| g.tasks()).filter(|t| t.status != "done").count();
        for (tab, label) in TABS.iter().take(4) {
            let on = self.panel_open && self.tab == *tab;
            let text = match tab {
                Tab::Goals => format!("{label}   {}", self.goals.len()),
                Tab::Tasks => format!("{label}   {open_tasks}"),
                _ => label.to_string(),
            };
            if ui.selectable_label(on, text).clicked() {
                self.panel_open = !on;
                self.tab = *tab;
                if *tab == Tab::Agents {
                    self.load_tickets(ui.ctx());
                }
            }
        }

        ui.add_space(14.0);
        ui.label(RichText::new("GẦN ĐÂY").weak().small());
        let q = self.search.to_lowercase();
        let mut pick = None;
        for (i, c) in self.chats.iter().enumerate() {
            if c.msgs.is_empty() || (!q.is_empty() && !c.title.to_lowercase().contains(&q)) {
                continue;
            }
            if ui.selectable_label(self.active == i, short(&c.title, 30)).clicked() {
                pick = Some(i);
            }
        }
        if let Some(i) = pick {
            self.active = i;
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(10.0);
            let (dot, txt) = match self.online {
                Some(true) => (GREEN, "Đã kết nối daemon"),
                Some(false) => (RED, "Mất kết nối daemon"),
                None => (GRAY, "Đang kết nối…"),
            };
            ui.label(RichText::new(format!("● {txt} · {}", self.api.addr)).color(dot).small());
            if ui.selectable_label(self.panel_open && self.tab == Tab::Settings, "Cài đặt").clicked() {
                self.panel_open = true;
                self.tab = Tab::Settings;
                self.load_policy(ui.ctx());
            }
            if ui.selectable_label(self.panel_open && self.tab == Tab::Playbooks, "Playbooks").clicked() {
                self.panel_open = true;
                self.tab = Tab::Playbooks;
            }
        });
    }

    // ---------- Chat o giua ----------

    fn chat_view(&mut self, ui: &mut egui::Ui) {
        let overdue = self.goals.iter().flat_map(|g| g.tasks()).filter(|t| is_overdue(t, &self.today)).count();
        let msgs = &self.chats[self.active].msgs;
        if msgs.is_empty() {
            ui.add_space(140.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Hôm nay mình làm gì, chủ sở hữu?").size(30.0));
                ui.add_space(8.0);
                ui.label(RichText::new(format!("{} mục tiêu · {} việc trễ hạn", self.goals.len(), overdue)).weak());
            });
            return;
        }
        let w = ui.available_width();
        for m in msgs {
            if m.me {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    egui::Frame::none()
                        .fill(ui.visuals().widgets.inactive.bg_fill)
                        .rounding(14.0)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_max_width(w * 0.75);
                            ui.label(RichText::new(&m.text).size(15.0));
                        });
                });
            } else {
                ui.label(RichText::new("Vivy").color(ACCENT).strong().small());
                if m.pending {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Vivy đang suy nghĩ…").weak());
                    });
                } else {
                    ui.label(RichText::new(&m.text).size(15.0));
                }
            }
            ui.add_space(14.0);
        }
    }

    fn composer(&mut self, ui: &mut egui::Ui) {
        let mut quick = None;
        if self.chats[self.active].msgs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for s in ["Tóm tắt tiến độ các mục tiêu", "Hôm nay tôi nên làm gì trước?", "Đề xuất kế hoạch cho mục tiêu đang trễ"] {
                    if ui.add(egui::Button::new(s).rounding(14.0)).clicked() {
                        quick = Some(s.to_string());
                    }
                }
            });
            ui.add_space(8.0);
        }
        let mut send = false;
        egui::Frame::none()
            .fill(ui.visuals().extreme_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .rounding(16.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let hint = if self.mode_agent { "Mô tả việc cần giao cho agent…" } else { "Nhắn Vivy… (Enter để gửi, Shift+Enter xuống dòng)" };
                let r = ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .hint_text(hint)
                        .desired_rows(2)
                        .frame(false)
                        .desired_width(f32::INFINITY),
                );
                if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                    send = true;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.selectable_label(!self.mode_agent, "Chat").clicked() {
                        self.mode_agent = false;
                    }
                    if ui.selectable_label(self.mode_agent, "Giao việc cho agent").clicked() {
                        self.mode_agent = true;
                    }
                    if self.mode_agent {
                        for (code, label) in [("api", "Não API"), ("vivy", "Não Vivy")] {
                            if ui.selectable_label(self.agent_brain == Some(code), label).clicked() {
                                self.agent_brain = Some(code);
                            }
                        }
                    }
                    ui.separator();
                    let sel = self
                        .attach_goal
                        .and_then(|g| self.goals.get(g))
                        .map(|g| short(&g.title, 22))
                        .unwrap_or_else(|| "Gắn mục tiêu".into());
                    egui::ComboBox::from_id_salt("attach_goal").selected_text(sel).width(200.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.attach_goal, None, "Không gắn");
                        for (gi, g) in self.goals.iter().enumerate() {
                            ui.selectable_value(&mut self.attach_goal, Some(gi), &g.title);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new(" Gửi ↑ ").strong().color(Color32::WHITE)).fill(ACCENT).rounding(10.0);
                        if ui.add(btn).clicked() {
                            send = true;
                        }
                    });
                });
            });
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Mỗi lượt ghi rõ não trả lời: API hoặc Vivy").weak().small());
        });
        let ctx = ui.ctx().clone();
        if let Some(q) = quick {
            self.send(&ctx, q);
        } else if send {
            let t = self.input.trim().to_string();
            if !t.is_empty() {
                self.input.clear();
                self.send(&ctx, t);
            }
        }
    }

    // ---------- Bang dieu khien ben phai ----------

    fn panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Bảng điều khiển").strong().size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Đóng").clicked() {
                    self.panel_open = false;
                }
                if ui.small_button("Làm mới").clicked() {
                    let ctx = ui.ctx().clone();
                    self.refresh(&ctx);
                    self.load_tickets(&ctx);
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (t, l) in TABS {
                if ui.selectable_value(&mut self.tab, t, l).clicked() {
                    match t {
                        Tab::Agents => self.load_tickets(ui.ctx()),
                        Tab::Settings => self.load_policy(ui.ctx()),
                        _ => {}
                    }
                }
            }
        });
        ui.separator();
        let mut acts = Vec::new();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
            Tab::Overview => self.overview_ui(ui),
            Tab::Goals => self.goals_ui(ui, &mut acts),
            Tab::Tasks => self.tasks_ui(ui, &mut acts),
            Tab::Agents => self.agents_ui(ui),
            Tab::Playbooks => placeholder(ui, "Kho kinh nghiệm đã chưng cất.", "GET /api/v1/dsh/lessons"),
            Tab::Settings => self.settings_ui(ui),
        });
        let ctx = ui.ctx().clone();
        self.apply(&ctx, acts);
    }

    /// Provider order for `api` work: move up/down, switch on/off, daily plan state, test, save.
    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(format!("Daemon: {}", self.api.addr));
        ui.label(RichText::new("Đổi bằng biến môi trường VIVY_OPC_ADDR / VIVY_OPC_ROOT.").weak().small());
        ui.add_space(8.0);
        ui.label(RichText::new("Não API: thứ tự dùng provider").strong());
        ui.label(RichText::new("Việc giao cho não API đi provider đầu tiên đang mở; hết hạn mức ngày thì sang provider kế, hết cả thì sang Vivy.").weak().small());
        ui.add_space(4.0);
        let ctx = ui.ctx().clone();
        let Some(view) = self.policy.as_mut() else {
            if ui.button("Tải trạng thái provider").clicked() {
                self.load_policy(&ctx);
            }
            return;
        };
        let now = view.now_unix;
        let n = view.providers.len();
        let mut swap: Option<(usize, usize)> = None;
        let mut test: Option<String> = None;
        let mut reopen: Option<String> = None;
        let mut dirty = false;
        for (i, row) in view.providers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.add_enabled(i > 0, egui::Button::new("▲")).clicked() {
                    swap = Some((i, i - 1));
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("▼")).clicked() {
                    swap = Some((i, i + 1));
                }
                if ui.checkbox(&mut row.enabled, "").changed() {
                    dirty = true;
                }
                ui.label(format!("{}. {}", i + 1, row.provider_id));
                if !row.model_name.is_empty() {
                    ui.label(RichText::new(&row.model_name).weak().small());
                }
                let (txt, color) = match row.state.as_str() {
                    "open" => ("Mở".to_string(), GREEN),
                    "closed_today" => {
                        let left = row.closed_until.unwrap_or(now).saturating_sub(now);
                        (format!("Hết gói ngày, mở lại sau {} giờ {} phút", left / 3600, left % 3600 / 60), RED)
                    }
                    "no_key" => ("Chưa có khóa".to_string(), GRAY),
                    _ => ("Đang tắt".to_string(), GRAY),
                };
                ui.label(RichText::new(txt).color(color).small());
                if view.active_api.as_deref() == Some(row.provider_id.as_str()) {
                    ui.label(RichText::new("đang dùng").color(GREEN).small());
                }
                if ui.small_button("Thử kết nối").clicked() {
                    test = Some(row.provider_id.clone());
                }
                if row.state == "closed_today" && ui.small_button("Mở lại").clicked() {
                    reopen = Some(row.provider_id.clone());
                }
            });
        }
        if let Some((a, b)) = swap {
            view.providers.swap(a, b);
            dirty = true;
        }
        if dirty {
            self.policy_dirty = true;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(self.policy_dirty, egui::Button::new("Lưu thứ tự")).clicked() {
                let rows = self.policy.as_ref().map(|v| v.providers.clone()).unwrap_or_default();
                self.spawn(&ctx, move |api, tx| {
                    let _ = tx.send(Done::Policy(api.save_policy(&rows)));
                });
            }
            if ui.button("Tải lại").clicked() {
                self.load_policy(&ctx);
            }
            if self.policy_dirty {
                ui.label(RichText::new("Chưa lưu").color(RED).small());
            }
        });
        if let Some(pid) = test {
            self.spawn(&ctx, move |api, tx| {
                let r = api
                    .post("/api/v1/providers/test", json!({"provider_id": pid}))
                    .map(|v| format!("Thử {pid}: {}", v.get("message").and_then(|m| m.as_str()).unwrap_or("OK")));
                let _ = tx.send(Done::Info(r));
            });
        }
        if let Some(pid) = reopen {
            self.spawn(&ctx, move |api, tx| {
                if let Err(e) = api.post("/api/v1/brain/quota/reopen", json!({"provider_id": pid})) {
                    let _ = tx.send(Done::Info(Err(e)));
                }
                let _ = tx.send(Done::Policy(api.policy()));
            });
        }
    }

    fn overview_ui(&mut self, ui: &mut egui::Ui) {
        if self.goals.is_empty() {
            ui.label("Chưa có mục tiêu nào. Tạo ở tab Mục tiêu.");
            if ui.button("+ Tạo mục tiêu").clicked() {
                self.tab = Tab::Goals;
            }
            return;
        }
        let mut go = false;
        for g in &self.goals {
            let (d, t) = counts(g.tasks());
            let frac = if t == 0 { 0.0 } else { d as f32 / t as f32 };
            let r = egui::Frame::group(ui.style()).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    goal_pill(ui, g, &self.today);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{:.0}%", frac * 100.0)).monospace());
                    });
                });
                ui.label(RichText::new(&g.title).strong());
                ui.add(egui::ProgressBar::new(frac));
                let dl = g.deadline.as_deref().map(fmt_date).unwrap_or_else(|| "--".into());
                ui.label(RichText::new(format!("{d}/{t} việc xong · hạn {dl}")).weak().small());
            });
            if r.response.interact(egui::Sense::click()).clicked() {
                go = true;
            }
            ui.add_space(4.0);
        }
        if go {
            self.tab = Tab::Goals;
        }
        ui.add_space(8.0);
        ui.label(RichText::new("VIỆC CẦN LÀM").weak().small());
        let mut list: Vec<&TaskDto> = self.goals.iter().flat_map(|g| g.tasks()).filter(|t| t.status != "done").collect();
        list.sort_by_key(|t| (!is_overdue(t, &self.today), t.status != "running"));
        for t in list.into_iter().take(8) {
            ui.horizontal_wrapped(|ui| {
                task_pill(ui, t, &self.today);
                ui.label(&t.title);
            });
        }
    }

    fn goals_ui(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        // Form tao muc tieu
        egui::Frame::group(ui.style()).rounding(8.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Mục tiêu mới").strong());
            let title = self.inputs.entry("goal".into()).or_default();
            ui.add(egui::TextEdit::singleline(title).hint_text("Tên mục tiêu dài hạn").desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                let dl = self.inputs.entry("goal_dl".into()).or_default();
                ui.add(egui::TextEdit::singleline(dl).hint_text("Hạn: 2026-12-31").desired_width(130.0));
                if ui.button("Thêm mục tiêu").clicked() {
                    let t = self.inputs.get("goal").cloned().unwrap_or_default();
                    let d = self.inputs.get("goal_dl").cloned().unwrap_or_default();
                    if !t.trim().is_empty() {
                        acts.push(Action::AddGoal(t.trim().into(), valid_date(&d)));
                        self.inputs.remove("goal");
                        self.inputs.remove("goal_dl");
                    }
                }
            });
        });
        ui.add_space(6.0);

        for g in &self.goals {
            let (d, t) = counts(g.tasks());
            let head = RichText::new(format!("{}   {d}/{t}", g.title)).strong();
            egui::CollapsingHeader::new(head).id_salt(("goal", g.id)).default_open(true).show(ui, |ui| {
                for p in &g.plans {
                    let (pd, pt) = counts(p.tasks.iter());
                    egui::CollapsingHeader::new(format!("{}   {pd}/{pt}", p.title)).id_salt(("plan", p.id)).default_open(true).show(ui, |ui| {
                        for tk in &p.tasks {
                            let mut done = tk.status == "done";
                            ui.horizontal_wrapped(|ui| {
                                if ui.checkbox(&mut done, &tk.title).changed() {
                                    acts.push(Action::Status(tk.id, if done { "done" } else { "todo" }));
                                }
                                if tk.status == "running" {
                                    pill(ui, if tk.ticket_id.is_some() { "Agent" } else { "Đang làm" }, BLUE);
                                }
                                if is_overdue(tk, &self.today) {
                                    pill(ui, "Trễ hạn", RED);
                                }
                                if let Some(d) = &tk.due {
                                    ui.label(RichText::new(fmt_date(d)).weak().small());
                                }
                            });
                        }
                        let key = format!("p{}", p.id);
                        ui.horizontal(|ui| {
                            let buf = self.inputs.entry(key.clone()).or_default();
                            let r = ui.add(egui::TextEdit::singleline(buf).hint_text("+ việc mới").desired_width(200.0));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui.small_button("Thêm").clicked() || enter) && !buf.trim().is_empty() {
                                acts.push(Action::AddTask(p.id, buf.trim().into(), None));
                                buf.clear();
                            }
                        });
                    });
                }
                let key = format!("g{}", g.id);
                ui.horizontal(|ui| {
                    let buf = self.inputs.entry(key).or_default();
                    let r = ui.add(egui::TextEdit::singleline(buf).hint_text("+ kế hoạch mới").desired_width(200.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.small_button("Thêm").clicked() || enter) && !buf.trim().is_empty() {
                        acts.push(Action::AddPlan(g.id, buf.trim().into()));
                        buf.clear();
                    }
                });
            });
        }
    }

    fn tasks_ui(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let plans: Vec<(i64, String)> = self
            .goals
            .iter()
            .flat_map(|g| g.plans.iter().map(move |p| (p.id, format!("{} › {}", short(&g.title, 18), p.title))))
            .collect();
        if plans.is_empty() {
            ui.label("Cần có ít nhất một mục tiêu và kế hoạch. Tạo ở tab Mục tiêu.");
        } else {
            if self.task_plan.is_none_or(|id| !plans.iter().any(|(p, _)| *p == id)) {
                self.task_plan = Some(plans[0].0);
            }
            ui.horizontal_wrapped(|ui| {
                let sel = plans.iter().find(|(p, _)| Some(*p) == self.task_plan).map(|x| x.1.clone()).unwrap_or_default();
                egui::ComboBox::from_id_salt("task_plan").selected_text(short(&sel, 34)).width(240.0).show_ui(ui, |ui| {
                    for (pid, name) in &plans {
                        ui.selectable_value(&mut self.task_plan, Some(*pid), name);
                    }
                });
                let buf = self.inputs.entry("task".into()).or_default();
                ui.add(egui::TextEdit::singleline(buf).hint_text("Thêm nhiệm vụ…").desired_width(180.0));
                if ui.button("+ Thêm").clicked() && !buf.trim().is_empty() {
                    if let Some(pid) = self.task_plan {
                        acts.push(Action::AddTask(pid, buf.trim().into(), None));
                        buf.clear();
                    }
                }
            });
        }
        ui.add_space(6.0);
        let cols_def = [("todo", "Chờ"), ("running", "Đang chạy"), ("done", "Xong")];
        ui.columns(3, |cols| {
            for (ci, (st, name)) in cols_def.iter().enumerate() {
                let ui = &mut cols[ci];
                let list: Vec<&TaskDto> = self.goals.iter().flat_map(|g| g.tasks()).filter(|t| t.status == *st).collect();
                ui.label(RichText::new(format!("{name} ({})", list.len())).strong());
                for t in list {
                    egui::Frame::group(ui.style()).rounding(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(&t.title);
                        if let Some(d) = &t.due {
                            ui.label(RichText::new(format!("hạn {}", fmt_date(d))).weak().small());
                        }
                        ui.horizontal(|ui| {
                            if is_overdue(t, &self.today) {
                                pill(ui, "Trễ", RED);
                            } else if t.ticket_id.is_some() {
                                pill(ui, "Agent", BLUE);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ci < 2 && ui.small_button("▶").clicked() {
                                    acts.push(Action::Status(t.id, cols_def[ci + 1].0));
                                }
                                if ci > 0 && ui.small_button("◀").clicked() {
                                    acts.push(Action::Status(t.id, cols_def[ci - 1].0));
                                }
                            });
                        });
                    });
                }
            }
        });
    }

    fn agents_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("NHIỆM VỤ ĐÃ GIAO CHO AGENT").weak().small());
        let mut any = false;
        for t in self.goals.iter().flat_map(|g| g.tasks()).filter(|t| t.ticket_id.is_some()) {
            any = true;
            ui.horizontal_wrapped(|ui| {
                match t.status.as_str() {
                    "done" => pill(ui, "Xong", GREEN),
                    "running" => pill(ui, "Đang chạy", BLUE),
                    // Ticket dong ma khong xong (loi vinh vien / bo): cho giao lai.
                    _ => pill(ui, "Dừng, giao lại", RED),
                }
                ui.label(&t.title);
            });
        }
        if !any {
            ui.label(RichText::new("Chưa có. Bật “Giao việc cho agent” ở ô chat để giao.").weak());
        }
        ui.add_space(10.0);
        ui.label(RichText::new(format!("TICKET GẦN ĐÂY ({})", self.tickets.len())).weak().small());
        for t in &self.tickets {
            ui.horizontal_wrapped(|ui| {
                if t.ended.is_some() {
                    pill(ui, "Kết thúc", GRAY);
                } else {
                    pill(ui, "Mở", BLUE);
                }
                ui.label(&t.title);
                ui.label(RichText::new(short(&t.id, 14)).weak().small().monospace());
            });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if !self.maximized_once {
            self.maximized_once = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        if self.last_refresh.elapsed() > Duration::from_secs(20) {
            self.refresh(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs(20));

        egui::SidePanel::left("sidebar").exact_width(250.0).resizable(false).show(ctx, |ui| self.sidebar(ui));

        if self.panel_open {
            egui::SidePanel::right("panel").default_width(470.0).min_width(380.0).show(ctx, |ui| self.panel(ui));
        }

        if let Some(err) = self.error.clone() {
            egui::TopBottomPanel::top("banner").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&err).color(RED));
                    if self.online == Some(false) {
                        ui.label(RichText::new("Chạy scripts\\start_gateway_hidden.ps1 nếu daemon chưa bật.").weak().small());
                    }
                    if ui.small_button("Thử lại").clicked() {
                        self.error = None;
                        self.refresh(ctx);
                    }
                    if ui.small_button("Ẩn").clicked() {
                        self.error = None;
                    }
                });
            });
        }

        egui::TopBottomPanel::bottom("composer")
            .show_separator_line(false)
            .frame(egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::symmetric(16.0, 12.0)))
            .show(ctx, |ui| centered(ui, CHAT_W, |ui| self.composer(ui)));

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.add_space(18.0);
                centered(ui, CHAT_W, |ui| self.chat_view(ui));
            });
        });
    }
}

// ---------------- Tien ich ----------------

fn counts<'a>(it: impl Iterator<Item = &'a TaskDto>) -> (usize, usize) {
    let mut d = 0;
    let mut t = 0;
    for x in it {
        t += 1;
        if x.status == "done" {
            d += 1;
        }
    }
    (d, t)
}

fn is_overdue(t: &TaskDto, today: &str) -> bool {
    t.status != "done" && t.due.as_deref().is_some_and(|d| valid_date(d).is_some() && d < today)
}

/// Chi nhan dinh dang YYYY-MM-DD
fn valid_date(s: &str) -> Option<String> {
    let s = s.trim();
    let b = s.as_bytes();
    let ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    ok.then(|| s.to_string())
}

fn fmt_date(s: &str) -> String {
    if valid_date(s).is_some() {
        format!("{}/{}", &s[8..10], &s[5..7])
    } else {
        s.to_string()
    }
}

/// Ngay hien tai theo gio Viet Nam (UTC+7), dang YYYY-MM-DD
fn today() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + 7 * 3600;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn centered(ui: &mut egui::Ui, max: f32, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width().min(max);
    let pad = ((ui.available_width() - w) / 2.0).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(w);
            add(ui);
        });
    });
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.18))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).small().strong());
        });
}

fn goal_pill(ui: &mut egui::Ui, g: &GoalDto, today: &str) {
    let (d, t) = counts(g.tasks());
    let late = g.tasks().any(|x| is_overdue(x, today));
    let past = g.deadline.as_deref().is_some_and(|dl| valid_date(dl).is_some() && dl < today);
    if t > 0 && d == t {
        pill(ui, "Hoàn thành", GREEN)
    } else if past {
        pill(ui, "Quá hạn", RED)
    } else if late {
        pill(ui, "Có việc trễ", AMBER)
    } else {
        pill(ui, "Đang làm", BLUE)
    }
}

fn task_pill(ui: &mut egui::Ui, t: &TaskDto, today: &str) {
    if is_overdue(t, today) {
        return pill(ui, "Trễ hạn", RED);
    }
    match t.status.as_str() {
        "running" if t.ticket_id.is_some() => pill(ui, "Agent", BLUE),
        "running" => pill(ui, "Đang làm", BLUE),
        "done" => pill(ui, "Xong", GREEN),
        _ => pill(ui, "Chờ", GRAY),
    }
}

fn placeholder(ui: &mut egui::Ui, desc: &str, api: &str) {
    ui.label(desc);
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Sẽ nối: {api}")).monospace().weak().small());
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), FontData::from_owned(bytes));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "segoe".into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
    });
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_min_inner_size([960.0, 600.0])
            .with_maximized(true)
            .with_title("Vivy OPC"),
        #[cfg(feature = "wgpu")]
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("Vivy OPC", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(valid_date(" 2026-12-31 "), Some("2026-12-31".into()));
        assert_eq!(valid_date("31/12"), None);
        assert_eq!(fmt_date("2026-12-05"), "05/12");
        let t = today();
        assert!(valid_date(&t).is_some(), "{t}");
    }

    #[test]
    fn overdue_rules() {
        let mk = |status: &str, due: Option<&str>| TaskDto {
            id: 1,
            title: "x".into(),
            status: status.into(),
            due: due.map(String::from),
            ticket_id: None,
        };
        assert!(is_overdue(&mk("todo", Some("2026-11-01")), "2026-11-29"));
        assert!(!is_overdue(&mk("done", Some("2026-11-01")), "2026-11-29"));
        assert!(!is_overdue(&mk("todo", Some("2026-12-01")), "2026-11-29"));
        assert!(!is_overdue(&mk("todo", None), "2026-11-29"));
    }

    #[test]
    fn parse_tree_json() {
        let v = json!([{"id":1,"title":"G","deadline":null,"status":"active","plans":[
            {"id":2,"goal_id":1,"title":"P","tasks":[{"id":3,"plan_id":2,"title":"T","status":"done","due":null,"ticket_id":null,"updated_ms":0}]}]}]);
        let g: Vec<GoalDto> = serde_json::from_value(v).unwrap();
        assert_eq!(counts(g[0].tasks()), (1, 1));
    }
}
