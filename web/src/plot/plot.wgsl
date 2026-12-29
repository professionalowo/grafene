// Each instance is a segment of a line, or of an area if the radius is 0
struct Out {
    @builtin(position) position: vec4f,
    @location(0) p: vec2f,
    @location(1) @interpolate(flat) ends: vec4f,
    @location(2) @interpolate(flat) color: vec4f,
    @location(3) @interpolate(flat) radius: f32,
}

@vertex fn vertex(
    @builtin(vertex_index) i: u32,
    @location(0) ends: vec4f,
    @location(1) floors: vec2f,
    @location(2) color: vec4f,
    @location(3) view: vec3f,
) -> Out {
    // Two triangles: u runs along the line, v across it
    let u = f32(i == 1u || i == 2u || i == 4u);
    let v = f32(i == 2u || i == 4u || i == 5u);
    let radius = view.z;
    var p: vec2f;
    if radius == 0.0 {
        let top = mix(ends.xy, ends.zw, u);
        p = vec2f(top.x, mix(top.y, mix(floors.x, floors.y, u), v));
    } else {
        let d = ends.zw - ends.xy;
        let along = select(vec2f(1.0, 0.0), normalize(d), dot(d, d) > 0.0) * (radius + 1.0);
        let across = vec2f(-along.y, along.x);
        p = mix(ends.xy - along, ends.zw + along, u) + across * (v * 2.0 - 1.0);
    }
    var out: Out;
    out.position = vec4f(p.x / view.x * 2.0 - 1.0, 1.0 - p.y / view.y * 2.0, 0.0, 1.0);
    out.p = p;
    out.ends = ends;
    out.color = color;
    out.radius = radius;
    return out;
}

@fragment fn fragment(in: Out) -> @location(0) vec4f {
    if in.radius == 0.0 { return in.color; }
    // The distance to the segment gives round caps and soft edges without multisampling
    let d = in.ends.zw - in.ends.xy;
    let q = in.p - in.ends.xy;
    let t = clamp(dot(q, d) / max(dot(d, d), 1e-6), 0.0, 1.0);
    return in.color * clamp(in.radius + 0.5 - length(q - d * t), 0.0, 1.0);
}
