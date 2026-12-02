@group(0) @binding(0) var<uniform> view_projection: mat4x4<f32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) bary: vec3<f32>,
    @location(3) style: vec2<f32>,
}

@vertex
fn vertex(
    @builtin(vertex_index) index: u32,
    @location(3) style: vec2<f32>,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
) -> VertexOutput {
    var bary = vec3(0.0);
    bary[index % 3u] = 1.0;
    return VertexOutput(view_projection * vec4(position, 1.0), normal, color, bary, style);
}

@fragment
fn fragment(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let edges = input.bary / max(fwidth(input.bary), vec3(0.000001));
    // Screen-door opacity keeps transparent surfaces independent of draw order.
    let pixel = vec2<u32>(input.position.xy);
    let mask = array<u32,16>(0,8,2,10,12,4,14,6,3,11,1,9,15,7,13,5);
    if input.style.x <= f32(mask[(pixel.x % 4u) + 4u * (pixel.y % 4u)]) / 16.0 ||
        (input.style.y > 0.5 && min(edges.x, min(edges.y, edges.z)) > 1.0) { discard; }
    let normal = select(-input.normal, input.normal, front);
    let key = max(dot(normal, normalize(vec3(0.3, -0.6, 1.0))), 0.0);
    let fill = max(dot(normal, normalize(vec3(-0.8, 0.3, 0.5))), 0.0);
    let color = input.color * (0.36 + 0.49 * key + 0.15 * fill);
    return vec4(color, 1.0);
}
