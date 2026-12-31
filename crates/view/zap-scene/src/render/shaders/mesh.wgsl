// Instanced 3D bodies with one directional light.

struct MeshIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) model0: vec4<f32>,
    @location(3) model1: vec4<f32>,
    @location(4) model2: vec4<f32>,
    @location(5) model3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) pick: u32,
};

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) pick: u32,
    // Millimeters in front of the section.
    @location(3) beyond: f32,
};

@vertex
fn vs_mesh(input: MeshIn) -> MeshOut {
    let model = mat4x4<f32>(input.model0, input.model1, input.model2, input.model3);
    var out: MeshOut;
    let world = model * vec4<f32>(input.position, 1.0);
    out.clip = camera.view_proj * world;
    out.beyond = beyond_section(world.xyz);
    // Transforms are rotations and translations only, so the model matrix also maps normals.
    out.normal = (model * vec4<f32>(input.normal, 0.0)).xyz;
    out.color = input.color;
    out.pick = input.pick;
    return out;
}

@fragment
fn fs_mesh_color(input: MeshOut) -> @location(0) vec4<f32> {
    if (is_cut(input.beyond)) {
        discard;
    }
    let n = normalize(input.normal);
    // Two-sided: imported meshes do not always have consistent winding.
    let diffuse = abs(dot(n, -camera.light_dir.xyz));
    let shade = 0.35 + 0.65 * diffuse;
    return output_color(vec4<f32>(input.color.rgb * shade, input.color.a));
}

@fragment
fn fs_mesh_pick(input: MeshOut) -> @location(0) u32 {
    if (is_cut(input.beyond)) {
        discard;
    }
    return input.pick;
}
