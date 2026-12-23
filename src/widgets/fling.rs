//! Lets a vertical scrollable glide on after a finger flicks it.

use cosmic::Element;
use cosmic::iced::core::clipboard::DndDestinationRectangles;
use cosmic::iced::core::widget::{Operation, Tree, tree};
use cosmic::iced::core::{
    Clipboard, Event, Layout, Length, Rectangle, Shell, Size, Vector, Widget, layout, mouse,
    overlay, renderer, touch, window,
};
use std::time::{Duration, Instant};

/// Only the end of the movement decides how fast the flick is.
const SAMPLE_WINDOW: Duration = Duration::from_millis(100);
/// A finger that rested this long before it was lifted did not flick.
const MAX_REST: Duration = Duration::from_millis(50);
/// Pixels per second.
const MIN_START_VELOCITY: f32 = 150.0;
const MAX_VELOCITY: f32 = 6000.0;
const STOP_VELOCITY: f32 = 20.0;
/// Fraction of the velocity lost per second, as an exponent.
const FRICTION: f32 = 3.0;

/// Wraps a [`cosmic::widget::scrollable`], which itself stops as soon as the finger is lifted.
pub struct Fling<'a, Message> {
    content: Element<'a, Message>,
}

impl<'a, Message> Fling<'a, Message> {
    pub fn new(content: impl Into<Element<'a, Message>>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

#[derive(Default)]
struct State {
    /// Finger being followed, and its recent positions.
    finger: Option<touch::Finger>,
    samples: Vec<(Instant, f32)>,
    /// The finger stopped a glide, so lifting it must not press what is below it.
    caught: bool,
    /// Velocity and time of the last step.
    glide: Option<(f32, Instant)>,
}

impl State {
    fn release_velocity(&self, now: Instant) -> Option<f32> {
        let (last, end) = *self.samples.last()?;
        let (first, start) = *self
            .samples
            .iter()
            .find(|(time, _)| last.duration_since(*time) <= SAMPLE_WINDOW)?;
        let elapsed = last.duration_since(first).as_secs_f32();
        if now.duration_since(last) > MAX_REST || elapsed <= 0.005 {
            return None;
        }
        let velocity = (end - start) / elapsed;
        (velocity.abs() >= MIN_START_VELOCITY).then(|| velocity.clamp(-MAX_VELOCITY, MAX_VELOCITY))
    }
}

impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for Fling<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation<()>,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let overflows = layout
            .children()
            .next()
            .is_some_and(|content| content.bounds().height > bounds.height);
        let mut event = event;
        let replacement;

        match event {
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                state.caught = state.glide.take().is_some();
                state.samples.clear();
                state.finger = (overflows && cursor.is_over(bounds)).then_some(*id);
                state.samples.push((Instant::now(), position.y));
            }
            Event::Touch(touch::Event::FingerMoved { id, position })
                if state.finger == Some(*id) =>
            {
                let now = Instant::now();
                state
                    .samples
                    .retain(|(time, _)| now.duration_since(*time) <= SAMPLE_WINDOW);
                state.samples.push((now, position.y));
            }
            Event::Touch(touch::Event::FingerLifted { id, position })
                if state.finger == Some(*id) =>
            {
                state.finger = None;
                let now = Instant::now();
                if let Some(velocity) = state.release_velocity(now) {
                    state.glide = Some((velocity, now));
                    shell.request_redraw();
                }
                if std::mem::take(&mut state.caught) {
                    replacement = Event::Touch(touch::Event::FingerLost {
                        id: *id,
                        position: *position,
                    });
                    event = &replacement;
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => state.finger = None,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) => {
                state.glide = None;
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some((velocity, last)) = state.glide.take() {
                    // A late frame must not turn into a jump.
                    let elapsed = now.duration_since(last).as_secs_f32().min(0.05);
                    // Scrolling through a wheel event keeps `on_scroll` working.
                    let step = Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels {
                            x: 0.0,
                            y: velocity * elapsed,
                        },
                    });
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &step,
                        layout,
                        mouse::Cursor::Available(bounds.center()),
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                    let velocity = velocity * (-FRICTION * elapsed).exp();
                    if velocity.abs() > STOP_VELOCITY {
                        state.glide = Some((velocity, *now));
                        shell.request_redraw();
                    }
                }
            }
            _ => {}
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }

    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        dnd_rectangles: &mut DndDestinationRectangles,
    ) {
        self.content.as_widget().drag_destinations(
            &tree.children[0],
            layout,
            renderer,
            dnd_rectangles,
        );
    }
}

impl<'a, Message: 'a> From<Fling<'a, Message>> for Element<'a, Message> {
    fn from(fling: Fling<'a, Message>) -> Self {
        Element::new(fling)
    }
}
