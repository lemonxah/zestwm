precision highp float;

#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform highp sampler2D ramp;
uniform highp sampler2D profile;
uniform float alpha;
uniform mat3 gamut;
uniform float has_ramp;
uniform float has_profile;
uniform float is_hdr;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

const float STEPS = 1024.0;
const float SIDE = 33.0;

vec3 through_profile(vec3 code) {
    vec3 at = clamp(code, 0.0, 1.0) * (SIDE - 1.0);
    float low = min(floor(at.b), SIDE - 2.0);
    vec2 place = vec2((low * SIDE + at.r + 0.5) / (SIDE * SIDE), (at.g + 0.5) / SIDE);
    vec3 one = texture2D(profile, place).rgb;
    vec3 other = texture2D(profile, place + vec2(1.0 / SIDE, 0.0)).rgb;
    return mix(one, other, at.b - low);
}

vec3 through_ramp(vec3 code) {
    vec3 usual = clamp(code, 0.0, 1.0);
    vec3 at = (usual * (STEPS - 1.0) + 0.5) / STEPS;
    vec3 shown = vec3(
        texture2D(ramp, vec2(at.r, 0.5)).r,
        texture2D(ramp, vec2(at.g, 0.5)).g,
        texture2D(ramp, vec2(at.b, 0.5)).b
    );
    return shown + (code - usual) * texture2D(ramp, vec2(1.0, 0.5)).rgb;
}

vec3 encoded(vec3 code) {
    vec3 shown = gamut * (sign(code) * pow(abs(code), vec3(2.2)));
    vec3 power = pow(clamp(shown, 0.0, 1.0), vec3(0.1593017578125));
    return pow((0.8359375 + 18.8515625 * power) / (1.0 + 18.6875 * power), vec3(78.84375));
}

void main() {
    vec3 code = texture2D(tex, v_coords).rgb;
    if (has_profile > 0.5) {
        code = through_profile(code);
    }
    if (has_ramp > 0.5) {
        code = through_ramp(code);
    }
    if (is_hdr > 0.5) {
        code = encoded(code);
    }
    gl_FragColor = vec4(code, 1.0);
}
