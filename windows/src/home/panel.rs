//! The right of the window: the tools, what goes on, what came out.

use pdfapp_core::ToolId;
use pdfapp_desk::{Stage, counted, percent};

use super::Home;
use super::commands::Command;
use crate::ui::icons::of_tool;
use crate::ui::{
    ButtonKind, Icon, Landmark, Length, Mood, Node, Picture, Surface, Task, TextStyle,
};

const MARGIN: f32 = 16.0;

/// What scrolls, between the search and what is always there.
pub(super) fn page(id: &'static str, name: &str, content: Vec<Node>) -> Node {
    let content = Node::column(content)
        .padding([MARGIN, 4.0, MARGIN, MARGIN])
        .width(Length::Fill);
    Node::scroll(id, name, content)
}

/// Always there, at the end of the panel.
pub(super) fn footer(content: Vec<Node>) -> Node {
    Node::column(content)
        .spacing(8.0)
        .padding([MARGIN, 8.0, MARGIN, MARGIN])
        .width(Length::Fill)
}

impl Home {
    pub(super) fn panel_view(&self) -> Node {
        let search = self.text("app.search");
        let search = Node::edit("search", search, self.desk.search())
            .hint(search)
            .icon(Icon::Search)
            .enabled(self.desk.stage() != Stage::Running);
        let search = Node::column(vec![search])
            .padding([MARGIN, MARGIN, MARGIN, 8.0])
            .width(Length::Fill);
        let stage = match self.desk.stage() {
            Stage::Tools => self.tools_view(),
            Stage::Options => self.options_view(),
            Stage::Running => self.running_view(),
            Stage::Results => self.results_view(),
        };
        let children = [search].into_iter().chain(stage).collect();
        Node::group("panel", self.text("app.tools"), children)
            .width(Length::Fixed(self.panel_width()))
            .height(Length::Fill)
            .landmark(Landmark::Navigation)
            .on(Surface::Panel)
    }

    fn tools_view(&self) -> Vec<Node> {
        let name = self.text("app.tools");
        let groups = self.desk.offered_tools();
        if groups.is_empty() {
            let nothing = self.text("app.search.nothing");
            let nothing = Node::text("tools.nothing", nothing, TextStyle::Body)
                .secondary()
                .told();
            return vec![page("tools", name, vec![nothing.width(Length::Fill)])];
        }
        let mut rows = Vec::new();
        for (index, group) in groups.into_iter().enumerate() {
            if let Some(title) = group.title {
                let title =
                    Node::text(format!("group.{index}"), title, TextStyle::Caption).heading(2);
                let above = if index == 0 { 4.0 } else { 14.0 };
                let title = Node::column(vec![title.secondary()]).padding([12.0, above, 12.0, 6.0]);
                rows.push(title);
            }
            for tool in group.tools {
                let row = Node::row(format!("tool.{}", tool.id.as_str()), tool.name)
                    .icon(of_tool(tool.id))
                    .tip(tool.description)
                    .help(tool.description);
                rows.push(if self.last_tool == Some(tool.id) {
                    row.entrance()
                } else {
                    row
                });
            }
        }
        let list = Node::list("tools.list", name, rows);
        let content = Node::column(vec![list])
            .padding([8.0, 0.0, 8.0, 12.0])
            .width(Length::Fill);
        vec![Node::scroll("tools", name, content)]
    }

    /// The way back and the title of a page.
    pub(super) fn header_of_page(&self, back: &str, title: &str) -> Node {
        let name = self.with_keys(self.text("app.menu.back"), Command::Back);
        // The words of the link start where the others do.
        let back = Node::button("back", back, ButtonKind::Link)
            .icon(Icon::Back)
            .tip(name)
            .help(self.text("app.menu.back"))
            .keys(self.keys_of(Command::Back));
        let back = Node::column(vec![back]).padding([0.0, 0.0, 0.0, 6.0]);
        Node::column(vec![
            back,
            Node::text("page.title", title, TextStyle::Subtitle).width(Length::Fill),
            Node::space(0.0, 2.0),
        ])
        .width(Length::Fill)
    }

    fn running_view(&self) -> Vec<Node> {
        let name = self.desk.tool().map_or("", |tool| tool.name);
        let done = self.desk.progress();
        // Rounded down: 100% must mean that nothing is left.
        let told = percent((done * 100.0).floor() / 100.0);
        let is_stopping = self.desk.is_stopping();
        let stop = if is_stopping {
            self.text("app.progress.stopping")
        } else {
            self.text("app.action.stop")
        };
        let content = vec![
            Node::space(0.0, 12.0),
            Node::text("page.title", name, TextStyle::Subtitle).width(Length::Fill),
            Node::space(0.0, 8.0),
            // The progress says it.
            Node::text("progress.percent", told, TextStyle::Large).silent(),
            Node::space(0.0, 8.0),
            Node::progress("progress", name, Some(done as f32)),
            Node::space(0.0, 12.0),
            Node::text(
                "progress.originals",
                self.text("app.progress.originals"),
                TextStyle::Caption,
            )
            .secondary()
            .width(Length::Fill),
        ];
        let stop = Node::button("stop", stop, ButtonKind::Secondary)
            .tip(self.with_keys(self.text("app.action.stop"), Command::Stop))
            .keys(self.keys_of(Command::Stop))
            .width(Length::Fill)
            .enabled(!is_stopping)
            .patient()
            .entrance();
        vec![page("running", name, content), footer(vec![stop])]
    }

    fn results_view(&self) -> Vec<Node> {
        let Some(summary) = self.desk.summary() else {
            return Vec::new();
        };
        let tool = self.desk.tool().map_or("", |tool| tool.name);
        let mut content = vec![
            self.header_of_page(tool, &summary.title()),
            Node::text("result.detail", summary.detail(), TextStyle::Body)
                .secondary()
                .width(Length::Fill),
        ];
        if let Some(place) = summary.place() {
            let folders = summary.folders().into_iter().take(20);
            let folders: Vec<String> = folders.map(|folder| folder.display().to_string()).collect();
            let side = self.icon_side();
            let line = Node::line(vec![
                Node::picture(Picture::Icon(Icon::Folder, Mood::Own), side, side),
                Node::text("result.place", place, TextStyle::Body)
                    .tip(folders.join("\n"))
                    .help(folders.join("\n"))
                    .width(Length::Fill),
            ]);
            content.push(Node::space(0.0, 10.0));
            content.push(line.spacing(8.0).width(Length::Fill));
        }
        if let Some(saving) = summary.saving() {
            let share = (1.0 - saving.fraction).clamp(0.0, 1.0) as f32;
            content.extend([
                Node::space(0.0, 16.0),
                Node::text("result.saving", saving.spoken, TextStyle::Large)
                    .written(saving.percent),
                Node::space(0.0, 4.0),
                Node::picture(Picture::Share(share), 0.0, 8.0).width(Length::Fill),
                Node::space(0.0, 8.0),
                Node::text("result.sizes", saving.sizes, TextStyle::Body).secondary(),
            ]);
        }
        content.push(Node::space(0.0, 18.0));
        if !summary.is_not_ready() {
            let (problems, more) = summary.told();
            for (index, problem) in problems.iter().enumerate() {
                content.push(self.note(
                    &format!("problem.{index}"),
                    (Icon::Warning, Mood::Warning),
                    Some(&problem.file),
                    (&problem.message, false),
                    None,
                ));
                content.push(Node::space(0.0, 8.0));
            }
            content.extend(more.map(|more| {
                Node::text("problem.more", more, TextStyle::Caption)
                    .secondary()
                    .width(Length::Fill)
            }));
        }
        for (index, note) in summary.notes().iter().enumerate() {
            let files = (note.files > 1).then(|| counted(self.lang, "app.files", note.files));
            content.push(self.note(
                &format!("notice.{index}"),
                (Icon::Info, Mood::Quiet),
                files.as_deref(),
                (&note.message, false),
                None,
            ));
            content.push(Node::space(0.0, 8.0));
        }
        let mut stage = vec![page("results", tool, content)];
        if !summary.created().is_empty() {
            let button = |id, key, kind| Node::button(id, self.text(key), kind).width(Length::Fill);
            let show = button("result.show", "app.menu.reveal", ButtonKind::Primary);
            let mut buttons = vec![show.entrance()];
            if summary.created().len() == 1 {
                buttons.push(button(
                    "result.open",
                    "app.menu.open",
                    ButtonKind::Secondary,
                ));
            }
            buttons.push(button(
                "result.continue",
                "app.action.continue",
                ButtonKind::Secondary,
            ));
            stage.push(footer(buttons));
        }
        stage
    }

    // What the person does.

    pub(super) fn panel_pressed(&mut self, id: &str) {
        if let Some(tool) = id.strip_prefix("tool.") {
            let tools = pdfapp_core::tools().iter();
            let tool = tools.map(|tool| tool.id).find(|id| id.as_str() == tool);
            if let Some(tool) = tool {
                self.choose(tool);
            }
            return;
        }
        let created = || {
            let summary = self.desk.summary();
            summary.map_or_else(Vec::new, |summary| summary.created().to_vec())
        };
        match id {
            "desk.choose" | "desk.add" => self.run(Command::AddFiles),
            "desk.undo" => self.run(Command::Undo),
            "desk.redo" => self.run(Command::Redo),
            "desk.menu" => self.main_menu(),
            "desk.stop-adding" => self.desk.stop_adding(),
            "back" => self.desk.go_back(),
            "start" => self.run(Command::Start),
            "stop" => self.run(Command::Stop),
            "notes.unlock" => self.desk.ask_passwords(),
            "notes.retry" => self.desk.retry(),
            "destination.choose" => self.destination_menu(),
            "result.show" => {
                let files = created();
                self.tasks.push(Task::ShowInFolder(files));
            }
            "result.open" => {
                let files = created();
                self.tasks.push(Task::Open(files));
            }
            "result.continue" => {
                // For another tool: from the first one.
                self.last_tool = None;
                self.desk.continue_with_results();
            }
            _ => {}
        }
    }

    fn first_tool(&self) -> Option<ToolId> {
        let groups = self.desk.offered_tools();
        let tools = groups.iter().flat_map(|group| &group.tools);
        tools.map(|tool| tool.id).next()
    }

    /// Enter in the search field.
    pub(super) fn choose_first_tool(&mut self) {
        if self.desk.stage() == Stage::Tools
            && !self.desk.search().trim().is_empty()
            && let Some(tool) = self.first_tool()
        {
            self.choose(tool);
            // The field stays where it is, with nothing more to do in it.
            self.tasks.push(Task::Enter);
        }
    }

    fn choose(&mut self, tool: ToolId) {
        self.desk.choose(tool);
        self.last_tool = Some(tool);
        self.awaits_pages = true;
    }

    /// The arrow down goes from the search to what was found.
    pub(super) fn focus_first_tool(&mut self) {
        if self.desk.stage() == Stage::Tools
            && let Some(tool) = self.first_tool()
        {
            let id = format!("tool.{}", tool.as_str());
            self.tasks.push(Task::Focus(id.into()));
        }
    }
}
