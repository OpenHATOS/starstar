@group(0) @binding(0) var<uniform> view_projection: mat4x4<f32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
}

@vertex
fn vertex(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> VertexOutput {
    return VertexOutput(view_projection * vec4(position, 1.0), normal);
}

@fragment
fn fragment(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = select(-input.normal, input.normal, front);
    let key = max(dot(normal, normalize(vec3(0.3, -0.6, 1.0))), 0.0);
    let fill = max(dot(normal, normalize(vec3(-0.8, 0.3, 0.5))), 0.0);
    let color = vec3(0.38, 0.74, 0.85) * (0.36 + 0.49 * key + 0.15 * fill);
    return vec4(color, 1.0);
}
