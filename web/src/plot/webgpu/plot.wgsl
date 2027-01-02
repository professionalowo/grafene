// Every curve is one triangle over the whole canvas, and each pixel measures its own distance to the line.
// So a curve covers each pixel only once, no matter how close its points are
struct View {
    // In device pixels
    size: vec2f,
    pad: f32,
    // Half the line width
    radius: f32,
    // How far new points have moved, from 0 to 1
    progress: f32,
}

// From 0 to 1, sorted by x within a curve
struct Point {
    x: f32,
    y: f32,
    floor: f32,
    // 1 if no line leads here from the point before
    start: u32,
    // Where a new point begins to move
    old_y: f32,
    old_floor: f32,
}

struct Style {
    color: vec3f,
    // Opacity of the area
    fill: f32,
    // Its points are first..end
    first: u32,
    end: u32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> points: array<Point>;
@group(0) @binding(2) var<storage, read> styles: array<Style>;

struct Out {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) curve: u32,
}

@vertex fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) curve: u32) -> Out {
    let x = select(-1.0, 3.0, corner == 1u);
    let y = select(-1.0, 3.0, corner == 2u);
    return Out(vec4f(x, y, 0.0, 1.0), curve);
}

fn inset(share: f32, length: f32) -> f32 {
    return mix(view.pad, length - view.pad, share);
}

fn top(i: u32) -> vec2f {
    let y = mix(points[i].old_y, points[i].y, view.progress);
    return vec2f(inset(points[i].x, view.size.x), inset(y, view.size.y));
}

fn bottom(i: u32) -> f32 {
    let floor = mix(points[i].old_floor, points[i].floor, view.progress);
    return inset(floor, view.size.y);
}

fn first_from(x: f32, style: Style) -> u32 {
    var low = style.first;
    var high = style.end;
    while low < high {
        let middle = (low + high) / 2u;
        if top(middle).x < x { low = middle + 1u; } else { high = middle; }
    }
    return low;
}

fn squared_distance(at: vec2f, a: vec2f, z: vec2f) -> f32 {
    let line = z - a;
    let t = clamp(dot(at - a, line) / max(dot(line, line), 1e-6), 0.0, 1.0);
    let away = at - a - line * t;
    return dot(away, away);
}

@fragment fn fragment(in: Out) -> @location(0) vec4f {
    let style = styles[in.curve];
    let at = in.position.xy;
    // Beyond this distance the soft edge has ended
    let reach = view.radius + 0.5;
    var nearest = reach * reach;
    var area = 0.0;
    for (var i = first_from(at.x - reach, style); i < style.end; i++) {
        let z = top(i);
        var a = z;
        if points[i].start == 0u {
            a = top(i - 1u);
            if a.x <= at.x && at.x < z.x {
                let share = (at.x - a.x) / (z.x - a.x);
                let upper = max(mix(a.y, z.y, share), at.y - 0.5);
                let lower = min(mix(bottom(i - 1u), bottom(i), share), at.y + 0.5);
                area = clamp(lower - upper, 0.0, 1.0);
            }
        }
        nearest = min(nearest, squared_distance(at, a, z));
        if z.x > at.x + reach { break; }
    }
    let line = clamp(reach - sqrt(nearest), 0.0, 1.0);
    // Premultiplied, the line lies on top of the area
    return vec4f(style.color, 1.0) * mix(area * style.fill, 1.0, line);
}
