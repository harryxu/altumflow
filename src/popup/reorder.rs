use crate::{settings::ProviderPlacement, translation::ProviderId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DropTarget {
    provider: ProviderId,
    placement: ProviderPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ProviderMove {
    pub dragged: ProviderId,
    pub target: ProviderId,
    pub placement: ProviderPlacement,
}

#[derive(Default)]
pub(super) struct ProviderDragState {
    dragged: Option<ProviderId>,
    drop_target: Option<DropTarget>,
}

impl ProviderDragState {
    pub fn is_dragged(&self, id: ProviderId, drag_active: bool) -> bool {
        drag_active && self.dragged == Some(id)
    }

    pub fn drop_placement(&self, id: ProviderId, drag_active: bool) -> Option<ProviderPlacement> {
        self.drop_target
            .filter(|target| drag_active && target.provider == id)
            .map(|target| target.placement)
    }

    pub fn on_drag_move(
        &mut self,
        dragged: ProviderId,
        target: ProviderId,
        inside_bounds: bool,
        cursor_y: f32,
        center_y: f32,
        ordered_ids: &[ProviderId],
    ) -> bool {
        let mut changed = false;
        if self.dragged != Some(dragged) {
            self.dragged = Some(dragged);
            changed = true;
        }
        if inside_bounds {
            let next = if dragged == target {
                None
            } else {
                let placement = if cursor_y < center_y {
                    ProviderPlacement::Before
                } else if cursor_y > center_y {
                    ProviderPlacement::After
                } else {
                    default_drop_placement(dragged, target, ordered_ids)
                };
                Some(DropTarget {
                    provider: target,
                    placement,
                })
            };
            if self.drop_target != next {
                self.drop_target = next;
                changed = true;
            }
        } else if self
            .drop_target
            .is_some_and(|current| current.provider == target)
        {
            self.drop_target = None;
            changed = true;
        }
        changed
    }

    pub fn on_drop(
        &mut self,
        dragged: ProviderId,
        target: ProviderId,
        ordered_ids: &[ProviderId],
    ) -> Option<ProviderMove> {
        let placement = self
            .drop_target
            .take()
            .filter(|current| current.provider == target)
            .map(|current| current.placement)
            .unwrap_or_else(|| default_drop_placement(dragged, target, ordered_ids));
        self.dragged = None;
        (dragged != target).then_some(ProviderMove {
            dragged,
            target,
            placement,
        })
    }
}

fn default_drop_placement(
    dragged: ProviderId,
    target: ProviderId,
    ordered_ids: &[ProviderId],
) -> ProviderPlacement {
    let dragged_ix = ordered_ids.iter().position(|&id| id == dragged);
    let target_ix = ordered_ids.iter().position(|&id| id == target);
    match (dragged_ix, target_ix) {
        (Some(from), Some(to)) if from > to => ProviderPlacement::Before,
        _ => ProviderPlacement::After,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: ProviderId = ProviderId("a");
    const B: ProviderId = ProviderId("b");
    const C: ProviderId = ProviderId("c");

    #[test]
    fn resolves_before_after_and_center_tie_breaking() {
        let order = [A, B, C];
        let mut state = ProviderDragState::default();

        assert!(state.on_drag_move(C, A, true, 10.0, 20.0, &order));
        assert_eq!(state.drop_placement(A, true), Some(ProviderPlacement::Before));

        assert!(state.on_drag_move(C, A, true, 30.0, 20.0, &order));
        assert_eq!(state.drop_placement(A, true), Some(ProviderPlacement::After));

        // Exact center tie-break: moving upward (C -> A) defaults to Before.
        assert!(state.on_drag_move(C, A, true, 20.0, 20.0, &order));
        assert_eq!(state.drop_placement(A, true), Some(ProviderPlacement::Before));

        // Exact center tie-break: moving downward (A -> C) defaults to After.
        assert!(state.on_drag_move(A, C, true, 20.0, 20.0, &order));
        assert_eq!(state.drop_placement(C, true), Some(ProviderPlacement::After));
    }

    #[test]
    fn leaving_bounds_and_self_hover_clear_drop_target() {
        let order = [A, B];
        let mut state = ProviderDragState::default();

        assert!(state.on_drag_move(B, A, true, 10.0, 20.0, &order));
        assert!(state.is_dragged(B, true));
        assert!(!state.is_dragged(B, false));

        // Leaving bounds of A clears its target.
        assert!(state.on_drag_move(B, A, false, 50.0, 20.0, &order));
        assert_eq!(state.drop_placement(A, true), None);

        // Hovering self never sets a drop target and dropping on self returns None.
        assert!(!state.on_drag_move(B, B, true, 10.0, 20.0, &order));
        assert_eq!(state.on_drop(B, B, &order), None);
        assert!(!state.is_dragged(B, true));
    }

    #[test]
    fn drop_commits_tracked_placement_and_resets_state() {
        let order = [A, B, C];
        let mut state = ProviderDragState::default();

        state.on_drag_move(A, C, true, 5.0, 20.0, &order);
        let mv = state.on_drop(A, C, &order);
        assert_eq!(
            mv,
            Some(ProviderMove {
                dragged: A,
                target: C,
                placement: ProviderPlacement::Before,
            })
        );
        assert!(!state.is_dragged(A, true));
        assert_eq!(state.drop_placement(C, true), None);
    }
}
