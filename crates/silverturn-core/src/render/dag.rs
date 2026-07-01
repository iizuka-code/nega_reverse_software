use crate::render::types::{
    PreviewTileRequest, RenderChange, RenderStage, ScheduledTile, TilePriority,
};
use std::collections::HashSet;

pub fn invalidated_stages(change: RenderChange) -> &'static [RenderStage] {
    match change {
        RenderChange::SourceRevision => &[
            RenderStage::Metadata,
            RenderStage::Decode,
            RenderStage::Proxy,
            RenderStage::CaptureWhiteBalanced,
            RenderStage::CameraTransformed,
            RenderStage::WorkingSpace,
            RenderStage::RollNormalized,
            RenderStage::Inverted,
            RenderStage::ToneMapped,
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::ProxySettings => &[
            RenderStage::Proxy,
            RenderStage::CaptureWhiteBalanced,
            RenderStage::CameraTransformed,
            RenderStage::WorkingSpace,
            RenderStage::RollNormalized,
            RenderStage::Inverted,
            RenderStage::ToneMapped,
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
        ],
        RenderChange::CaptureWhiteBalance => &[
            RenderStage::CaptureWhiteBalanced,
            RenderStage::CameraTransformed,
            RenderStage::WorkingSpace,
            RenderStage::RollNormalized,
            RenderStage::Inverted,
            RenderStage::ToneMapped,
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::CameraTransform => &[
            RenderStage::CameraTransformed,
            RenderStage::WorkingSpace,
            RenderStage::RollNormalized,
            RenderStage::Inverted,
            RenderStage::ToneMapped,
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::RollProfile => &[
            RenderStage::RollNormalized,
            RenderStage::Inverted,
            RenderStage::ToneMapped,
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::Tone => &[
            RenderStage::Edited,
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::Geometry => &[
            RenderStage::Geometry,
            RenderStage::Statistics,
            RenderStage::DisplayMip,
            RenderStage::DisplayTile,
            RenderStage::ExportOutput,
        ],
        RenderChange::Display => &[RenderStage::DisplayMip, RenderStage::DisplayTile],
    }
}

pub fn schedule_tiles(
    tiles_x: u32,
    tiles_y: u32,
    request: &PreviewTileRequest,
) -> Vec<ScheduledTile> {
    if tiles_x == 0 || tiles_y == 0 {
        return Vec::new();
    }

    let all_tiles: Vec<(u32, u32)> = (0..tiles_y)
        .flat_map(|tile_y| (0..tiles_x).map(move |tile_x| (tile_x, tile_y)))
        .collect();
    let visible_tiles = if request.visible_tiles.is_empty() {
        all_tiles.clone()
    } else {
        request
            .visible_tiles
            .iter()
            .copied()
            .filter(|&(tile_x, tile_y)| tile_x < tiles_x && tile_y < tiles_y)
            .collect()
    };

    let visible_set: HashSet<(u32, u32)> = visible_tiles.iter().copied().collect();
    let mut neighbor_tiles = Vec::new();
    let mut neighbor_set = HashSet::new();

    for &(tile_x, tile_y) in &visible_tiles {
        let min_x = tile_x.saturating_sub(request.neighbor_radius);
        let min_y = tile_y.saturating_sub(request.neighbor_radius);
        let max_x = (tile_x + request.neighbor_radius).min(tiles_x - 1);
        let max_y = (tile_y + request.neighbor_radius).min(tiles_y - 1);

        for current_y in min_y..=max_y {
            for current_x in min_x..=max_x {
                let candidate = (current_x, current_y);
                if visible_set.contains(&candidate) || !neighbor_set.insert(candidate) {
                    continue;
                }
                neighbor_tiles.push(candidate);
            }
        }
    }

    let mut scheduled = Vec::with_capacity(all_tiles.len());
    for tile_xy in visible_tiles {
        scheduled.push(ScheduledTile {
            mip_level: request.mip_level,
            tile_xy,
            priority: TilePriority::Visible,
        });
    }
    for tile_xy in neighbor_tiles {
        scheduled.push(ScheduledTile {
            mip_level: request.mip_level,
            tile_xy,
            priority: TilePriority::Neighbor,
        });
    }
    for tile_xy in all_tiles {
        if visible_set.contains(&tile_xy) || neighbor_set.contains(&tile_xy) {
            continue;
        }
        scheduled.push(ScheduledTile {
            mip_level: request.mip_level,
            tile_xy,
            priority: TilePriority::Prefetch,
        });
    }

    scheduled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_change_invalidates_only_geometry_downstream() {
        let stages = invalidated_stages(RenderChange::Geometry);

        assert!(stages.contains(&RenderStage::Geometry));
        assert!(stages.contains(&RenderStage::DisplayTile));
        assert!(!stages.contains(&RenderStage::Edited));
        assert!(!stages.contains(&RenderStage::RollNormalized));
    }

    #[test]
    fn tone_change_invalidates_color_edit_downstream_but_not_roll_normalization() {
        let stages = invalidated_stages(RenderChange::Tone);

        assert!(stages.contains(&RenderStage::Edited));
        assert!(stages.contains(&RenderStage::Geometry));
        assert!(stages.contains(&RenderStage::DisplayMip));
        assert!(!stages.contains(&RenderStage::ToneMapped));
    }

    #[test]
    fn schedule_tiles_orders_visible_then_neighbors_then_prefetch() {
        let request = PreviewTileRequest {
            mip_level: 2,
            visible_tiles: vec![(1, 1)],
            neighbor_radius: 1,
        };

        let scheduled = schedule_tiles(4, 3, &request);

        assert_eq!(scheduled.first().map(|tile| tile.tile_xy), Some((1, 1)));
        assert_eq!(
            scheduled[0].priority,
            TilePriority::Visible,
            "visible tile should lead the schedule"
        );
        assert!(
            scheduled[1..9]
                .iter()
                .all(|tile| tile.priority == TilePriority::Neighbor),
            "neighbor ring should be scheduled before prefetch"
        );
        assert!(
            scheduled[9..]
                .iter()
                .all(|tile| tile.priority == TilePriority::Prefetch),
            "remaining tiles should fall through to prefetch"
        );
        assert!(scheduled
            .iter()
            .all(|tile| tile.mip_level == request.mip_level));
    }
}
