//! shell-compositor — 多窗格 `SurfmanOffscreenTile` 合成 / GPU Fence / 显存预算（总书 2.2 / 2.3）。
//!
//! 显存按 `宽 × 高 × 4B/px × 缓冲数` 计：4K（3840×2160）单缓冲 ≈ 33MB、双缓冲 ≈ 66MB；
//! 逻辑 4K@2x（7680×4320）单缓冲 ≈ 132MB、双缓冲 ≈ 265MB。默认显存预算表以
//! 「同屏活跃 `Surface` 个数 × 单面字节」硬约束（默认 4 个 4K@2x 双缓冲面 ≈ 1.06GB）；
//! 超出上限的折叠窗格自动切换至 `HeadlessNoOp` 或触发 `Cold-Evicted`。

use shell_tiling::PaneId;

pub const BYTES_PER_PX: u64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceBackend {
    /// 活跃合成面（占用显存预算）
    SurfmanOffscreen,
    /// 无窗口/折叠窗格：不占显存，保留 WebRender 上下文
    HeadlessNoOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceSpec {
    pub width_px: u32,
    pub height_px: u32,
    pub buffers: u32,
}

impl SurfaceSpec {
    pub fn new(width_px: u32, height_px: u32, buffers: u32) -> Self {
        Self {
            width_px,
            height_px,
            buffers,
        }
    }

    /// 单面字节 = 宽 × 高 × 4B/px × 缓冲数。
    pub fn bytes(&self) -> u64 {
        self.width_px as u64 * self.height_px as u64 * BYTES_PER_PX * self.buffers.max(1) as u64
    }

    pub fn uhd_4k(buffers: u32) -> Self {
        Self::new(3840, 2160, buffers)
    }

    pub fn uhd_4k_2x(buffers: u32) -> Self {
        Self::new(7680, 4320, buffers)
    }
}

#[derive(Clone, Debug)]
pub struct SurfaceBudget {
    pub max_bytes: u64,
    pub max_active_surfaces: usize,
}

impl SurfaceBudget {
    /// 默认预算：4 个 4K@2x 双缓冲面 ≈ 1.06GB。
    pub fn default_4k2x() -> Self {
        Self {
            max_bytes: 4 * SurfaceSpec::uhd_4k_2x(2).bytes(),
            max_active_surfaces: 4,
        }
    }

    pub fn new(max_bytes: u64, max_active_surfaces: usize) -> Self {
        Self {
            max_bytes,
            max_active_surfaces,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceError {
    BudgetExceeded { requested: u64, used: u64, max: u64 },
    SurfaceLimitReached { active: usize, max: usize },
    NotFound { pane: PaneId },
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub pane: PaneId,
    pub spec: SurfaceSpec,
    pub backend: SurfaceBackend,
    pub fence_pending: bool,
}

pub struct Compositor {
    budget: SurfaceBudget,
    surfaces: Vec<Surface>,
    fence_seq: u64,
    fence_log: Vec<(u64, PaneId)>,
    headless_fallbacks: Vec<PaneId>,
    cold_evict_requests: Vec<PaneId>,
}

impl Compositor {
    pub fn new(budget: SurfaceBudget) -> Self {
        Self {
            budget,
            surfaces: Vec::new(),
            fence_seq: 0,
            fence_log: Vec::new(),
            headless_fallbacks: Vec::new(),
            cold_evict_requests: Vec::new(),
        }
    }

    pub fn budget(&self) -> &SurfaceBudget {
        &self.budget
    }

    /// 当前活跃合成面占用的显存字节（`HeadlessNoOp` 不计）。
    pub fn used_bytes(&self) -> u64 {
        self.surfaces
            .iter()
            .filter(|s| s.backend == SurfaceBackend::SurfmanOffscreen)
            .map(|s| s.spec.bytes())
            .sum()
    }

    pub fn active_count(&self) -> usize {
        self.surfaces
            .iter()
            .filter(|s| s.backend == SurfaceBackend::SurfmanOffscreen)
            .count()
    }

    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    pub fn surface(&self, pane: PaneId) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.pane == pane)
    }

    /// 为窗格分配合成面：超预算/超活跃数时回退 `HeadlessNoOp`；
    /// 若窗格要求强制合成（`require_gpu`）则返回错误并登记冷驱逐请求。
    pub fn attach(
        &mut self,
        pane: PaneId,
        spec: SurfaceSpec,
        require_gpu: bool,
    ) -> Result<SurfaceBackend, SurfaceError> {
        self.detach(pane);
        let used = self.used_bytes();
        let active = self.active_count();
        let over_bytes = used + spec.bytes() > self.budget.max_bytes;
        let over_count = active >= self.budget.max_active_surfaces;
        if over_bytes || over_count {
            if require_gpu {
                self.cold_evict_requests.push(pane);
                if over_count {
                    return Err(SurfaceError::SurfaceLimitReached {
                        active,
                        max: self.budget.max_active_surfaces,
                    });
                }
                return Err(SurfaceError::BudgetExceeded {
                    requested: spec.bytes(),
                    used,
                    max: self.budget.max_bytes,
                });
            }
            self.headless_fallbacks.push(pane);
            self.surfaces.push(Surface {
                pane,
                spec,
                backend: SurfaceBackend::HeadlessNoOp,
                fence_pending: false,
            });
            return Ok(SurfaceBackend::HeadlessNoOp);
        }
        self.surfaces.push(Surface {
            pane,
            spec,
            backend: SurfaceBackend::SurfmanOffscreen,
            fence_pending: false,
        });
        Ok(SurfaceBackend::SurfmanOffscreen)
    }

    /// 折叠/隐藏窗格：释放显存并切到 `HeadlessNoOp`。
    pub fn detach(&mut self, pane: PaneId) -> Option<SurfaceBackend> {
        let idx = self.surfaces.iter().position(|s| s.pane == pane)?;
        let s = self.surfaces.remove(idx);
        self.fence_log.retain(|(_, p)| *p != pane);
        Some(s.backend)
    }

    /// 合成提交：对活跃 `SurfmanOffscreen` 面插入 GPU Fence，返回本帧 fence 序号。
    pub fn present(&mut self, pane: PaneId) -> Option<u64> {
        let s = self.surfaces.iter_mut().find(|s| s.pane == pane)?;
        if s.backend != SurfaceBackend::SurfmanOffscreen {
            return None;
        }
        s.fence_pending = true;
        self.fence_seq += 1;
        let seq = self.fence_seq;
        self.fence_log.push((seq, pane));
        Some(seq)
    }

    /// 等待 fence 完成（按提交顺序）；未知序号返回 false。
    pub fn wait_fence(&mut self, fence_seq: u64) -> bool {
        let Some(idx) = self.fence_log.iter().position(|(s, _)| *s == fence_seq) else {
            return false;
        };
        let (_, pane) = self.fence_log.remove(idx);
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.pane == pane) {
            s.fence_pending = false;
        }
        true
    }

    pub fn headless_fallbacks(&self) -> &[PaneId] {
        &self.headless_fallbacks
    }

    pub fn cold_evict_requests(&self) -> &[PaneId] {
        &self.cold_evict_requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_bytes_match_4k_math() {
        // 4K 单缓冲 ≈ 33MB、双缓冲 ≈ 66MB
        assert_eq!(SurfaceSpec::uhd_4k(1).bytes(), 33_177_600);
        assert_eq!(SurfaceSpec::uhd_4k(2).bytes(), 66_355_200);
        // 逻辑 4K@2x 单缓冲 ≈ 132MB、双缓冲 ≈ 265MB
        assert_eq!(SurfaceSpec::uhd_4k_2x(1).bytes(), 132_710_400);
        assert_eq!(SurfaceSpec::uhd_4k_2x(2).bytes(), 265_420_800);
        // 默认预算：4 个 4K@2x 双缓冲面 ≈ 1.06GB
        let b = SurfaceBudget::default_4k2x();
        assert_eq!(b.max_bytes, 4 * 265_420_800);
        assert_eq!(b.max_active_surfaces, 4);
    }

    #[test]
    fn budget_fallback_to_headless_and_cold_evict() {
        let spec = SurfaceSpec::uhd_4k_2x(2);
        let mut c = Compositor::new(SurfaceBudget::new(2 * spec.bytes(), 2));
        assert_eq!(
            c.attach(PaneId(1), spec, true).unwrap(),
            SurfaceBackend::SurfmanOffscreen
        );
        assert_eq!(
            c.attach(PaneId(2), spec, true).unwrap(),
            SurfaceBackend::SurfmanOffscreen
        );
        assert_eq!(c.active_count(), 2);
        assert_eq!(c.used_bytes(), 2 * spec.bytes());

        // 折叠窗格（不要求 GPU）→ 自动回退 HeadlessNoOp，不占显存
        assert_eq!(
            c.attach(PaneId(3), spec, false).unwrap(),
            SurfaceBackend::HeadlessNoOp
        );
        assert_eq!(c.headless_fallbacks(), &[PaneId(3)]);
        assert_eq!(c.used_bytes(), 2 * spec.bytes());
        assert_eq!(c.active_count(), 2);

        // 要求 GPU 的新窗格 → 超活跃数上限，登记冷驱逐请求
        let err = c.attach(PaneId(4), spec, true).unwrap_err();
        assert_eq!(err, SurfaceError::SurfaceLimitReached { active: 2, max: 2 });
        assert_eq!(c.cold_evict_requests(), &[PaneId(4)]);

        // 释放一个活跃面后，新窗格可正常合成
        assert_eq!(c.detach(PaneId(1)), Some(SurfaceBackend::SurfmanOffscreen));
        assert_eq!(c.active_count(), 1);
        assert_eq!(
            c.attach(PaneId(4), spec, true).unwrap(),
            SurfaceBackend::SurfmanOffscreen
        );
        assert_eq!(c.used_bytes(), 2 * spec.bytes());
    }

    #[test]
    fn gpu_fence_ordering_and_headless_no_submit() {
        let spec = SurfaceSpec::uhd_4k(2);
        let mut c = Compositor::new(SurfaceBudget::new(2 * spec.bytes(), 2));
        c.attach(PaneId(1), spec, true).unwrap();
        c.attach(PaneId(2), spec, true).unwrap();
        c.attach(PaneId(3), spec, false).unwrap(); // HeadlessNoOp

        let f1 = c.present(PaneId(1)).unwrap();
        let f2 = c.present(PaneId(2)).unwrap();
        assert_eq!((f1, f2), (1, 2));
        assert!(c.surface(PaneId(1)).unwrap().fence_pending);
        assert!(c.surface(PaneId(2)).unwrap().fence_pending);
        // HeadlessNoOp 不提交 GPU
        assert_eq!(c.present(PaneId(3)), None);

        assert!(c.wait_fence(f1));
        assert!(!c.surface(PaneId(1)).unwrap().fence_pending);
        assert!(c.surface(PaneId(2)).unwrap().fence_pending);
        assert!(c.wait_fence(f2));
        assert!(!c.wait_fence(f2), "fence already waited");
        assert!(!c.wait_fence(999));
    }
}
