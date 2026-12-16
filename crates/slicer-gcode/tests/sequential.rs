use starstar_slicer_gcode::{
    SequentialConfig, SequentialInstance, order_sequential_instances, validate_sequential_clearance,
};

fn inst(
    object_idx: usize,
    instance_idx: usize,
    cx: f64,
    cy: f64,
    max_z: f64,
) -> SequentialInstance {
    SequentialInstance {
        object_idx,
        instance_idx,
        center_x_mm: cx,
        center_y_mm: cy,
        min_xy_mm: [cx - 10.0, cy - 10.0],
        max_xy_mm: [cx + 10.0, cy + 10.0],
        max_z_mm: max_z,
    }
}

#[test]
fn sequential_orders_shortest_first_then_nearest() {
    let instances = vec![
        inst(0, 0, 150.0, 150.0, 30.0),
        inst(1, 0, 100.0, 100.0, 10.0),
        inst(2, 0, 30.0, 30.0, 10.0),
    ];
    let cfg = SequentialConfig {
        complete_objects: true,
        ..Default::default()
    };
    let order = order_sequential_instances(&instances, cfg);
    assert_eq!(order, vec![2, 1, 0]);
}

#[test]
fn sequential_clearance_detects_collision_and_allows_spaced() {
    let cfg = SequentialConfig {
        complete_objects: true,
        clearance_radius_mm: 20.0,
        clearance_height_mm: 15.0,
    };
    let colliding = vec![inst(0, 0, 50.0, 50.0, 25.0), inst(1, 0, 75.0, 50.0, 25.0)];
    assert!(validate_sequential_clearance(&colliding, cfg).is_err());

    let spaced = vec![inst(0, 0, 50.0, 50.0, 25.0), inst(1, 0, 120.0, 50.0, 25.0)];
    assert!(validate_sequential_clearance(&spaced, cfg).is_ok());
}
