use starstar_slicer_mesh::load_3mf_bytes;

#[test]
fn loads_box_20_transformed_3mf_with_transform_and_config() {
    let bytes = include_bytes!("../../slicer-conformance/corpus/models/box-20-transformed.3mf");
    let model = load_3mf_bytes(bytes).expect("valid 3MF");
    assert_eq!(model.objects.len(), 1);
    let obj = &model.objects[0];
    assert_ne!(obj.mesh.its.vertices.len(), 0);
    assert_ne!(obj.mesh.its.indices.len(), 0);
}
