precision highp float;

uniform sampler2D tex;
uniform vec2 reach;
uniform vec4 finish;
varying vec2 at;

float noise(vec2 at) {
    vec3 mixed = fract(vec3(at.xyx) * 0.1031);
    mixed += dot(mixed, mixed.yzx + 33.33);
    return fract((mixed.x + mixed.y) * mixed.z);
}

void main() {
    vec4 sum = texture2D(tex, at + vec2(-reach.x * 2.0, 0.0));
    sum += texture2D(tex, at + vec2(reach.x * 2.0, 0.0));
    sum += texture2D(tex, at + vec2(0.0, -reach.y * 2.0));
    sum += texture2D(tex, at + vec2(0.0, reach.y * 2.0));
    sum += texture2D(tex, at + vec2(-reach.x, reach.y)) * 2.0;
    sum += texture2D(tex, at + vec2(reach.x, reach.y)) * 2.0;
    sum += texture2D(tex, at + vec2(reach.x, -reach.y)) * 2.0;
    sum += texture2D(tex, at + vec2(-reach.x, -reach.y)) * 2.0;
    vec3 color = sum.rgb / 12.0;
    if (finish.w > 0.0) {
        color = mix(vec3(dot(color, vec3(0.2126, 0.7152, 0.0722))), color, 1.0 + finish.x);
        color = (color - 0.5) * finish.z + 0.5;
        color += (noise(gl_FragCoord.xy) - 0.5) * finish.y;
    }
    gl_FragColor = vec4(max(color, 0.0), 1.0);
}
