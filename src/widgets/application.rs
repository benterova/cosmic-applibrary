//! A widget that can be dragged and dropped.

use crate::app::AppSource;
use core::str;
use cosmic::iced::alignment::Vertical;
use cosmic::iced::clipboard::mime::{AllowedMimeTypes, AsMimeTypes};
use cosmic::iced::core::alignment::Horizontal;
use cosmic::iced::core::widget::{Operation, Tree, tree};
use cosmic::iced::core::{
    Alignment, Clipboard, Event, Length, Point, Rectangle, Shell, Widget, layout, mouse, overlay,
    renderer, touch, window,
};
use cosmic::iced::widget::{column, text};
use cosmic::iced::{Size, Vector};
use cosmic::widget::{
    button, container, dnd_source, icon, {self},
};
use cosmic::{Element, theme};
use std::borrow::Cow;
use std::cell::RefCell;
use std::iter;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;
use std::time::{Duration, Instant};

pub const MIME_TYPE: &str = "text/uri-list";

/// How long a finger has to rest on an application to open its context menu.
const LONG_PRESS: Duration = Duration::from_millis(500);
/// Movement that turns a press into a scroll. Matches the threshold of the scrollable.
const LONG_PRESS_SLOP: f32 = 10.0;

/// A widget that can be dragged and dropped.
#[allow(missing_debug_implementations)]
pub struct ApplicationButton<'a, Message> {
    content: Element<'a, Message>,
    on_right_release: Box<dyn Fn(Rectangle) -> Message + 'a>,

    // Optional icon, and text
    source_icon: Option<Element<'a, Message>>,
    tablet_mode: bool,
}

impl<'a, Message: Clone + 'static> ApplicationButton<'a, Message> {
    /// Creates a new [`ApplicationButton`].
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        widget_id: widget::Id,
        name: &str,
        icon_handle: icon::Handle,
        path: &Option<PathBuf>,
        on_right_release: impl Fn(Rectangle) -> Message + 'a,
        on_pressed: Option<Message>,
        source: Option<&(AppSource, Option<icon::Handle>)>,
        selected: bool,
        on_start: Option<Message>,
        on_finish: Option<Message>,
        on_cancel: Option<Message>,
        tablet_mode: bool,
    ) -> Self {
        let icon_size = if tablet_mode { 96.0 } else { 72.0 };
        let cosmic::cosmic_theme::Spacing {
            space_xxs, space_s, ..
        } = theme::active().cosmic().spacing;

        let (source_icon, source_suffix_len) = match source {
            Some((source, source_icon_handle)) => {
                let source_name = source.to_string();
                (
                    source_icon_handle.as_ref().map(|i| {
                        Element::from(
                            container(app_source_icon(i.clone()))
                                .class(cosmic::theme::Container::Card)
                                .width(Length::Fixed(24.0))
                                .height(Length::Fixed(24.0))
                                .align_x(Horizontal::Center)
                                .align_y(Vertical::Center),
                        )
                    }),
                    source_name.len().saturating_add(3), // 3 for the parentheses
                )
            }
            None => (None, 0),
        };
        let max_name_len = 27 - source_suffix_len;
        let name = if name.len() > max_name_len {
            if let Some((source, ..)) = source {
                format!("{name:.17}... ({source})")
            } else {
                format!("{name:.24}...")
            }
        } else if let Some((source, ..)) = source {
            format!("{name} ({source})")
        } else {
            name.to_string()
        };
        let path_ = path.clone();
        let content = dnd_source(
            button::custom(
                column![
                    icon_handle
                        .clone()
                        .icon()
                        .width(Length::Fixed(icon_size))
                        .height(Length::Fixed(icon_size)),
                    container(
                        text(name)
                            .size(14.0)
                            .width(Length::Shrink)
                            .align_x(text::Alignment::Center)
                    )
                    .align_x(Horizontal::Center)
                    .width(Length::Fill)
                    .height(Length::Fixed(40.0))
                ]
                .width(Length::Fixed(120.0))
                .height(Length::Fixed(icon_size + 48.0))
                .spacing(space_xxs)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            )
            .id(widget_id)
            .selected(selected)
            .width(Length::FillPortion(1))
            .class(theme::Button::IconVertical)
            .padding(space_s)
            .on_press_maybe(on_pressed.clone()),
        )
        .drag_icon(move |_| {
            (
                icon_handle
                    .clone()
                    .icon()
                    .width(Length::Fixed(icon_size))
                    .height(Length::Fixed(icon_size))
                    .into(),
                tree::State::None,
                cosmic::iced::Vector::ZERO,
            )
        })
        .drag_content(move || AppletString(path_.clone().unwrap()))
        .on_start(on_start)
        .on_cancel(on_cancel)
        .on_finish(on_finish)
        .into();
        Self {
            content,
            on_right_release: Box::new(on_right_release),
            source_icon,
            tablet_mode,
        }
    }
}

impl<Message> ApplicationButton<'_, Message> {
    /// Bounds passed with a request for the context menu.
    fn menu_anchor(&self, layout: layout::Layout<'_>) -> Rectangle {
        if self.tablet_mode {
            // Relative to the surface. The grid does not report its scroll offset in tablet mode,
            // because every report rebuilds the whole view.
            layout.bounds() - layout.virtual_offset()
        } else {
            layout.bounds()
        }
    }
}

impl<'a, Message> From<ApplicationButton<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(dnd_source: ApplicationButton<'a, Message>) -> Element<'a, Message> {
        Element::new(dnd_source)
    }
}

impl<'a, Message> Widget<Message, cosmic::Theme, cosmic::Renderer>
    for ApplicationButton<'a, Message>
where
    Message: Clone,
{
    fn children(&self) -> Vec<Tree> {
        iter::once(Tree::new(&self.content))
            .chain(self.source_icon.as_ref().map(|i| Tree::new(i)))
            .collect()
    }

    fn diff(&mut self, tree: &mut Tree) {
        let mut children: Vec<_> = iter::once(&mut self.content)
            .chain(self.source_icon.as_mut())
            .collect();
        tree.diff_children(children.as_mut_slice());
    }

    fn size(&self) -> cosmic::iced::core::Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = self.size();
        let tree = RefCell::new(tree);
        layout(
            renderer,
            limits,
            size.width,
            size.height,
            u32::MAX,
            u32::MAX,
            |renderer, limits| {
                let content_state = &mut tree.borrow_mut().children[0];
                self.content
                    .as_widget_mut()
                    .layout(content_state, renderer, limits)
            },
            self.source_icon.as_mut(),
            |renderer, limits, icon| {
                let icon_state = &mut tree.borrow_mut().children[1];
                icon.as_widget_mut().layout(icon_state, renderer, limits)
            },
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::theme::Theme,
        renderer_style: &renderer::Style,
        layout: layout::Layout<'_>,
        cursor_position: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use cosmic::iced::core::Renderer;
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            renderer_style,
            layout.children().next().unwrap(),
            cursor_position,
            viewport,
        );

        if let Some((icon, (l, bounds))) = self.source_icon.as_ref().zip(
            layout
                .children()
                .nth(1)
                .and_then(|l| viewport.intersection(&l.bounds()).map(|b| (l, b))),
        ) {
            renderer.with_layer(bounds, |renderer| {
                icon.as_widget().draw(
                    &tree.children[1],
                    renderer,
                    theme,
                    renderer_style,
                    l,
                    cursor_position,
                    viewport,
                )
            });
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: layout::Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation<()>,
    ) {
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().unwrap(),
                renderer,
                operation,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: layout::Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            viewport,
            translation,
        )
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: layout::Layout<'_>,
        cursor_position: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let mut event = event;
        // Sent to the button in place of the event that completes a long press, so that lifting
        // the finger does not launch the application as well.
        let lost;

        if self.tablet_mode {
            match event {
                Event::Touch(touch::Event::FingerPressed { id, position })
                    if cursor_position.is_over(layout.bounds()) =>
                {
                    let deadline = Instant::now() + LONG_PRESS;
                    state.long_press = Some(LongPress {
                        finger: *id,
                        position: *position,
                        deadline,
                        fired: false,
                    });
                    shell.request_redraw_at(deadline);
                }
                Event::Touch(touch::Event::FingerPressed { .. }) => state.long_press = None,
                Event::Touch(touch::Event::FingerMoved { id, position }) => {
                    if let Some(press) = state.long_press.filter(|press| press.finger == *id) {
                        if press.fired {
                            // Keep the grid still below the open menu.
                            shell.capture_event();
                            return;
                        }
                        if press.position.distance(*position) >= LONG_PRESS_SLOP {
                            state.long_press = None;
                        }
                    }
                }
                Event::Touch(
                    touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. },
                ) => state.long_press = None,
                Event::Window(window::Event::RedrawRequested(now)) => {
                    if let Some(press) = state.long_press.as_mut().filter(|press| !press.fired) {
                        if *now >= press.deadline {
                            press.fired = true;
                            shell.publish(self.on_right_release.as_ref()(self.menu_anchor(layout)));
                            lost = Event::Touch(touch::Event::FingerLost {
                                id: press.finger,
                                position: press.position,
                            });
                            event = &lost;
                        } else {
                            shell.request_redraw_at(press.deadline);
                        }
                    }
                }
                _ => {}
            }
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().unwrap(),
            cursor_position,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if cursor_position.is_over(layout.bounds()) {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                    state.right_press = true;
                    shell.capture_event();
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))
                    if state.right_press =>
                {
                    shell.publish(self.on_right_release.as_ref()(self.menu_anchor(layout)));
                    state.right_press = false;
                    shell.capture_event();
                }
                _ => {}
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: layout::Layout<'_>,
        cursor_position: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.children().next().unwrap(),
            cursor_position,
            viewport,
            renderer,
        )
    }
}

/// Computes the layout of a [`ApplicationButton`].
#[allow(clippy::too_many_arguments)]
pub fn layout<'a, Renderer, M>(
    renderer: &Renderer,
    limits: &layout::Limits,
    width: Length,
    height: Length,
    max_height: u32,
    max_width: u32,
    layout_content: impl FnOnce(&Renderer, &layout::Limits) -> layout::Node,
    icon: Option<&mut Element<'a, M>>,
    layout_icon: impl FnOnce(&Renderer, &layout::Limits, &mut Element<'a, M>) -> layout::Node,
) -> layout::Node {
    let limits = limits
        .loose()
        .max_height(max_height as f32)
        .max_width(max_width as f32)
        .width(width)
        .height(height);

    let content = layout_content(renderer, &limits);
    let size = limits.resolve(width, height, content.size());
    let mut children = vec![content];
    let app_icon_node = &children[0].children()[0].children()[0].children()[0];
    if let Some(icon) = icon {
        let app_icon_size = app_icon_node.size();
        let mut icon_node = layout_icon(
            renderer,
            &layout::Limits::new(Size::new(24., 24.), Size::new(24., 24.)),
            icon,
        );
        icon_node = icon_node.move_to(app_icon_node.bounds().position());
        // translate to the bottom right corner
        icon_node = icon_node.translate(Vector::new(app_icon_size.width, app_icon_size.height));

        children.push(icon_node);
    }

    layout::Node::with_children(size, children)
}

/// A string which can be sent to the clipboard or drag-and-dropped.
#[derive(Debug, Clone)]
pub struct AppletString(pub PathBuf);

impl AllowedMimeTypes for AppletString {
    fn allowed() -> std::borrow::Cow<'static, [String]> {
        std::borrow::Cow::Owned(vec![MIME_TYPE.to_string()])
    }
}

impl TryFrom<(Vec<u8>, String)> for AppletString {
    type Error = anyhow::Error;

    fn try_from((value, mime): (Vec<u8>, String)) -> Result<Self, Self::Error> {
        if mime == MIME_TYPE {
            Ok(AppletString(
                url::Url::from_str(str::from_utf8(&value)?)?
                    .to_file_path()
                    .map_err(|_| anyhow::anyhow!("Invalid file path"))?,
            ))
        } else {
            Err(anyhow::anyhow!("Invalid mime"))
        }
    }
}

impl AsMimeTypes for AppletString {
    fn available(&self) -> std::borrow::Cow<'static, [String]> {
        std::borrow::Cow::Owned(vec![MIME_TYPE.to_string()])
    }

    fn as_bytes(&self, mime_type: &str) -> Option<std::borrow::Cow<'static, [u8]>> {
        if mime_type != MIME_TYPE {
            return None;
        }
        Some(Cow::Owned(
            url::Url::from_file_path(self.0.clone())
                .ok()?
                .to_string()
                .into_bytes(),
        ))
    }
}

#[derive(Debug, Default, Clone)]
pub struct State {
    right_press: bool,
    long_press: Option<LongPress>,
}

#[derive(Debug, Clone, Copy)]
struct LongPress {
    finger: touch::Finger,
    position: Point,
    deadline: Instant,
    fired: bool,
}

pub fn app_source_icon(handle: widget::icon::Handle) -> widget::Icon {
    let symbolic = handle.symbolic;
    handle.icon().size(16).class(if symbolic {
        cosmic::theme::Svg::Custom(Rc::new(|t| {
            let color = t.cosmic().on_primary_component_color().into();
            widget::svg::Style { color: Some(color) }
        }))
    } else {
        cosmic::theme::Svg::Default
    })
}
