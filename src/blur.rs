use crate::config;
use smithay::backend::renderer::gles::ffi::{self, Gles2, types::GLuint};
use smithay::backend::renderer::gles::{GlesError, link_program};
use smithay::utils::{Physical, Rectangle, Size};
use std::sync::{Arc, Mutex, PoisonError};

const VERTEX: &str = concat!("#version 100\n", include_str!("shaders/blur.vert"));
const DOWN: &str = concat!("#version 100\n", include_str!("shaders/down.frag"));
const UP: &str = concat!("#version 100\n", include_str!("shaders/up.frag"));
const CORNERS: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
const CONTRAST: f32 = 0.9;

type Trash = Arc<Mutex<Vec<Level>>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Amount {
    pub size: f32,
    pub passes: usize,
    pub vibrancy: f32,
    pub noise: f32,
}

#[derive(Clone, Copy)]
struct Program {
    id: GLuint,
    corner: GLuint,
    tex: i32,
    reach: i32,
    finish: i32,
}

pub(crate) struct Passes {
    down: Program,
    up: Program,
    trash: Trash,
}

#[derive(Clone, Copy, Default)]
struct Level {
    texture: GLuint,
    target: GLuint,
    size: (i32, i32),
}

pub(crate) struct Behind {
    levels: Vec<Level>,
    is_deep: bool,
    trash: Trash,
}

impl Amount {
    #[allow(clippy::cast_precision_loss)]
    pub fn of(blur: &config::Blur) -> Self {
        let percent = |number: i32| number as f32 / 100.0;
        Self {
            size: blur.size as f32,
            passes: usize::try_from(blur.passes).unwrap_or(1).max(1),
            vibrancy: percent(blur.vibrancy),
            noise: percent(blur.noise),
        }
    }
}

impl Program {
    #[allow(unsafe_code)]
    unsafe fn new(gl: &Gles2, fragment: &str) -> Result<Self, GlesError> {
        unsafe {
            let id = link_program(gl, VERTEX, fragment)?;
            let find = |name: &std::ffi::CStr| gl.GetUniformLocation(id, name.as_ptr().cast());
            Ok(Self {
                id,
                corner: gl
                    .GetAttribLocation(id, c"corner".as_ptr().cast())
                    .cast_unsigned(),
                tex: find(c"tex"),
                reach: find(c"reach"),
                finish: find(c"finish"),
            })
        }
    }
}

impl Passes {
    #[allow(unsafe_code)]
    pub fn new(gl: &Gles2) -> Result<Self, GlesError> {
        unsafe {
            Ok(Self {
                down: Program::new(gl, DOWN)?,
                up: Program::new(gl, UP)?,
                trash: Trash::default(),
            })
        }
    }

    pub fn behind(&self) -> Behind {
        Behind {
            levels: Vec::new(),
            is_deep: false,
            trash: self.trash.clone(),
        }
    }

    #[allow(unsafe_code)]
    pub fn sweep(&self, gl: &Gles2) {
        let mut trash = self.trash.lock().unwrap_or_else(PoisonError::into_inner);
        for level in trash.drain(..) {
            unsafe {
                gl.DeleteFramebuffers(1, &raw const level.target);
                gl.DeleteTextures(1, &raw const level.texture);
            }
        }
    }

    #[allow(unsafe_code, clippy::cast_precision_loss)]
    unsafe fn draw(
        &self,
        gl: &Gles2,
        (from, to): (Level, Level),
        amount: Amount,
        is_down: bool,
        is_last: bool,
    ) {
        let program = if is_down { self.down } else { self.up };
        let far = amount.size * if is_down { 1.0 } else { 0.25 };
        let finish = f32::from(u8::from(is_last));
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, to.target);
            gl.Viewport(0, 0, to.size.0, to.size.1);
            gl.UseProgram(program.id);
            gl.BindTexture(ffi::TEXTURE_2D, from.texture);
            gl.Uniform1i(program.tex, 0);
            gl.Uniform2f(
                program.reach,
                far / from.size.0 as f32,
                far / from.size.1 as f32,
            );
            if !is_down {
                gl.Uniform4f(
                    program.finish,
                    amount.vibrancy,
                    amount.noise,
                    CONTRAST,
                    finish,
                );
            }
            gl.EnableVertexAttribArray(program.corner);
            gl.VertexAttribDivisor(program.corner, 0);
            gl.VertexAttribPointer(
                program.corner,
                2,
                ffi::FLOAT,
                ffi::FALSE,
                0,
                CORNERS.as_ptr().cast(),
            );
            gl.DrawArrays(ffi::TRIANGLES, 0, 3);
            gl.DisableVertexAttribArray(program.corner);
        }
    }
}

impl Level {
    #[allow(unsafe_code)]
    unsafe fn new(gl: &Gles2, size: (i32, i32), is_deep: bool) -> Self {
        let (inside, layout) = if is_deep {
            (ffi::RGBA16F, ffi::HALF_FLOAT)
        } else {
            (ffi::RGB10_A2, ffi::UNSIGNED_INT_2_10_10_10_REV)
        };
        let mut level = Self {
            size,
            ..Self::default()
        };
        unsafe {
            gl.GenTextures(1, &raw mut level.texture);
            gl.BindTexture(ffi::TEXTURE_2D, level.texture);
            for (name, value) in [
                (ffi::TEXTURE_MIN_FILTER, ffi::LINEAR),
                (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR),
                (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE),
                (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE),
            ] {
                gl.TexParameteri(ffi::TEXTURE_2D, name, value.cast_signed());
            }
            gl.TexImage2D(
                ffi::TEXTURE_2D,
                0,
                inside.cast_signed(),
                size.0,
                size.1,
                0,
                ffi::RGBA,
                layout,
                std::ptr::null(),
            );
            gl.GenFramebuffers(1, &raw mut level.target);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, level.target);
            gl.FramebufferTexture2D(
                ffi::FRAMEBUFFER,
                ffi::COLOR_ATTACHMENT0,
                ffi::TEXTURE_2D,
                level.texture,
                0,
            );
        }
        level
    }
}

impl Behind {
    pub fn texture(&self) -> Option<GLuint> {
        self.levels.first().map(|level| level.texture)
    }

    fn throw_away(&mut self) {
        let mut trash = self.trash.lock().unwrap_or_else(PoisonError::into_inner);
        trash.append(&mut self.levels);
    }

    #[allow(unsafe_code)]
    unsafe fn prepare(&mut self, gl: &Gles2, size: (i32, i32), passes: usize, is_deep: bool) {
        let is_same = self.is_deep == is_deep
            && self.levels.len() == passes + 1
            && self.levels[0].size == size;
        if !is_same {
            self.throw_away();
            let half = |size: i32, times: usize| (size >> times).max(1);
            self.levels = (0..=passes)
                .map(|at| unsafe { Level::new(gl, (half(size.0, at), half(size.1, at)), is_deep) })
                .collect();
        }
        self.is_deep = is_deep;
    }

    #[allow(unsafe_code)]
    pub fn fill(
        &mut self,
        gl: &Gles2,
        passes: &Passes,
        from: Rectangle<i32, Physical>,
        screen: Size<i32, Physical>,
        amount: Amount,
    ) {
        passes.sweep(gl);
        let Rectangle { loc, size } = from;
        let (mut target, mut depth) = (0, 0);
        unsafe {
            gl.GetIntegerv(ffi::FRAMEBUFFER_BINDING, &raw mut target);
            gl.GetIntegerv(ffi::RED_BITS, &raw mut depth);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.Disable(ffi::BLEND);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
            self.prepare(gl, (size.w, size.h), amount.passes, depth > 10);
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, target.cast_unsigned());
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, self.levels[0].target);
            gl.BlitFramebuffer(
                loc.x,
                loc.y,
                loc.x + size.w,
                loc.y + size.h,
                0,
                0,
                size.w,
                size.h,
                ffi::COLOR_BUFFER_BIT,
                ffi::NEAREST,
            );
            for at in 0..amount.passes {
                let levels = (self.levels[at], self.levels[at + 1]);
                passes.draw(gl, levels, amount, true, false);
            }
            for at in (0..amount.passes).rev() {
                let levels = (self.levels[at + 1], self.levels[at]);
                passes.draw(gl, levels, amount, false, at == 0);
            }
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, target.cast_unsigned());
            gl.Viewport(0, 0, screen.w, screen.h);
            gl.Enable(ffi::BLEND);
            gl.Enable(ffi::SCISSOR_TEST);
        }
    }
}

impl Drop for Behind {
    fn drop(&mut self) {
        self.throw_away();
    }
}
