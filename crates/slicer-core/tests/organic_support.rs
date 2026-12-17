use starstar_slicer_core::{OrganicSupportConfig, generate_organic_supports};

#[test]
fn organic_support_grows_branches_downward_to_bed() {
    let zs = [0.2, 0.4, 0.6, 0.8];
    let tips = vec![vec![], vec![], vec![[50.0, 50.0]], vec![]];
    let layers = generate_organic_supports(&zs, &tips, OrganicSupportConfig::default());
    assert_eq!(layers.len(), 4);
    assert_eq!(layers[3].contours.len(), 0);
    assert_ne!(layers[2].contours.len(), 0);
    assert_ne!(layers[0].contours.len(), 0);
}
