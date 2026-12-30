precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 shape;
uniform vec4 corners;
uniform vec4 hole;
uniform vec4 inner;
uniform vec4 clip;
uniform vec4 clip_corners;
uniform mat4 early;
uniform mat4 late;
uniform vec4 first;
uniform vec4 last;
uniform vec3 across;
uniform float is_sided;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float outside(vec2 at, vec4 area, vec4 round_by) {
    vec2 middle = area.zw * 0.5;
    vec2 from = at - area.xy - middle;
    vec2 side = from.x < 0.0 ? round_by.xw : round_by.yz;
    float corner = from.y < 0.0 ? side.x : side.y;
    vec2 past = abs(from) - middle + corner;
    return length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - corner;
}

float reached(float along, float from, float to) {
    return clamp((along - from) / max(to - from, 0.00001), 0.0, 1.0);
}

vec4 sloped(vec2 at) {
    float along = dot(at - shape.xy - shape.zw * 0.5, across.xy) / across.z + 0.5;
    vec4 own = mix(early[0], early[1], reached(along, first.x, first.y));
    own = mix(own, early[2], reached(along, first.y, first.z));
    own = mix(own, early[3], reached(along, first.z, first.w));
    own = mix(own, late[0], reached(along, first.w, last.x));
    own = mix(own, late[1], reached(along, last.x, last.y));
    own = mix(own, late[2], reached(along, last.y, last.z));
    return mix(own, late[3], reached(along, last.z, last.w));
}

vec4 sided(vec2 at) {
    vec2 end = shape.xy + shape.zw;
    vec4 wide = vec4(hole.y - shape.y, end.x - hole.x - hole.z, end.y - hole.y - hole.w, hole.x - shape.x);
    vec4 away = vec4(at.y - shape.y, end.x - at.x, end.y - at.y, at.x - shape.x) / max(wide, 0.001);
    float least = min(min(away.x, away.y), min(away.z, away.w));
    if (away.x <= least) {
        return early[0];
    }
    if (away.y <= least) {
        return early[1];
    }
    return away.z <= least ? early[2] : early[3];
}

void main() {
    vec2 at = v_coords * size;
    float whole = clamp(0.5 - outside(at, shape, corners), 0.0, 1.0);
    float empty = clamp(0.5 - outside(at, hole, inner), 0.0, 1.0);
    float kept = clamp(0.5 - outside(at, clip, clip_corners), 0.0, 1.0);
    vec4 own = is_sided > 0.5 ? sided(at) : sloped(at);
    gl_FragColor = own * whole * (1.0 - empty) * kept * alpha;
}
