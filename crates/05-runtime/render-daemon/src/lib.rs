//! Runtime pipeline primitives for explicit scene registration and render jobs.
mod server;
use denoiser::{CheckedDenoiser, MockDenoiser};
use path_tracer::{
    CancellationToken, ControlledRenderError, EngineProgress, MockRenderer as EngineMockRenderer,
};
use protocol::{
    Aovs, RenderError, RenderErrorCode, RenderEvent, RenderId, RenderProgress, RenderRequest,
    RendererBackend,
};
use scene_graph::{contracts::SceneId, Scene};
pub use server::LocalRenderServer;
use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex, RwLock},
    thread::{self, JoinHandle},
};

#[derive(Clone, Default)]
pub struct SceneRegistry(Arc<RwLock<HashMap<SceneId, Arc<Scene>>>>);
impl SceneRegistry {
    pub fn register(&self, id: SceneId, scene: Scene) -> Result<(), RenderError> {
        scene.validate().map_err(|e| RenderError {
            code: RenderErrorCode::InvalidScene,
            message: e.to_string(),
        })?;
        self.0
            .write()
            .map_err(|_| internal("scene registry poisoned"))?
            .insert(id, Arc::new(scene));
        Ok(())
    }
    pub fn get(&self, id: &SceneId) -> Result<Arc<Scene>, RenderError> {
        self.0
            .read()
            .map_err(|_| internal("scene registry poisoned"))?
            .get(id)
            .cloned()
            .ok_or_else(|| RenderError {
                code: RenderErrorCode::SceneUnavailable,
                message: "scene id is not registered".into(),
            })
    }
    pub fn remove(&self, id: &SceneId) -> Result<bool, RenderError> {
        Ok(self
            .0
            .write()
            .map_err(|_| internal("scene registry poisoned"))?
            .remove(id)
            .is_some())
    }
}

fn internal(message: &str) -> RenderError {
    RenderError {
        code: RenderErrorCode::InternalError,
        message: message.into(),
    }
}

/// Owned completion data for an accepted job. Beauty is denoised when requested.
pub struct RenderOutput {
    pub aovs: Aovs,
    pub beauty: Vec<[f32; 4]>,
}

/// An event and, only on `Completed`, the complete owned result.
pub struct JobMessage {
    pub event: RenderEvent,
    pub output: Option<RenderOutput>,
}

struct ActiveJob {
    token: CancellationToken,
    worker: Option<JoinHandle<()>>,
}

trait JobPipeline: Send + Sync {
    fn render(
        &self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, ControlledRenderError>;
    fn denoise(&self, aovs: &Aovs) -> Result<Vec<[f32; 4]>, String>;
}

struct ProductionPipeline;
impl JobPipeline for ProductionPipeline {
    fn render(
        &self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, ControlledRenderError> {
        EngineMockRenderer.render_controlled_typed(scene, request, token, progress)
    }
    fn denoise(&self, aovs: &Aovs) -> Result<Vec<[f32; 4]>, String> {
        MockDenoiser.denoise_checked(aovs).map_err(|error| error.0)
    }
}

/// Internal asynchronous runtime API. Each accepted request owns a worker and channel.
pub struct RenderJobManager {
    scenes: SceneRegistry,
    jobs: Arc<Mutex<HashMap<RenderId, ActiveJob>>>,
}

impl RenderJobManager {
    pub fn new(scenes: SceneRegistry) -> Self {
        Self {
            scenes,
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Resolves the scene before spawning and returns immediately with an owned event receiver.
    pub fn submit(
        &self,
        request: RenderRequest,
    ) -> Result<mpsc::Receiver<JobMessage>, RenderError> {
        self.submit_with_pipeline(request, Arc::new(ProductionPipeline))
    }

    fn submit_with_pipeline(
        &self,
        request: RenderRequest,
        pipeline: Arc<dyn JobPipeline>,
    ) -> Result<mpsc::Receiver<JobMessage>, RenderError> {
        let scene = self.scenes.get(&request.scene_id)?;
        let token = CancellationToken::new();
        let (tx, rx) = mpsc::channel();
        let mut jobs = self
            .jobs
            .lock()
            .map_err(|_| internal("job registry poisoned"))?;
        if jobs.contains_key(&request.render_id) {
            return Err(RenderError {
                code: RenderErrorCode::InvalidRequest,
                message: "render id already exists".into(),
            });
        }
        let worker_token = token.clone();
        let render_id = request.render_id.clone();
        let worker = thread::Builder::new()
            .name(format!("render-{}", request.render_id.0))
            .spawn(move || {
                let id = request.render_id.clone();
                let _ = tx.send(JobMessage {
                    event: RenderEvent::Accepted {
                        render_id: id.clone(),
                    },
                    output: None,
                });
                let rendered =
                    pipeline.render(&scene, &request, &worker_token, &mut |p: EngineProgress| {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Progress {
                                render_id: p.render_id,
                                progress: RenderProgress {
                                    fraction: p.fraction,
                                    completed_units: p.completed_units,
                                    total_units: p.total_units,
                                },
                            },
                            output: None,
                        });
                    });
                match rendered {
                    Ok(aovs) => {
                        let expected = (aovs.width as usize).checked_mul(aovs.height as usize);
                        let valid_aovs = expected.is_some_and(|count| {
                            count > 0
                                && aovs.beauty.len() == count
                                && aovs.albedo.len() == count
                                && aovs.normal.len() == count
                                && aovs
                                    .beauty
                                    .iter()
                                    .chain(&aovs.albedo)
                                    .chain(&aovs.normal)
                                    .flatten()
                                    .all(|value| value.is_finite())
                        });
                        if !valid_aovs {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Failed {
                                    render_id: id,
                                    error: RenderError {
                                        code: RenderErrorCode::RenderFailure,
                                        message: "renderer produced invalid AOV buffers".into(),
                                    },
                                },
                                output: None,
                            });
                            return;
                        }
                        if worker_token.is_cancelled() {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Cancelled { render_id: id },
                                output: None,
                            });
                            return;
                        }
                        let beauty = if request.settings.denoise {
                            match pipeline.denoise(&aovs) {
                                Ok(pixels) => pixels,
                                Err(error) => {
                                    let _ = tx.send(JobMessage {
                                        event: RenderEvent::Failed {
                                            render_id: id,
                                            error: RenderError {
                                                code: RenderErrorCode::NeuralFailure,
                                                message: error,
                                            },
                                        },
                                        output: None,
                                    });
                                    return;
                                }
                            }
                        } else {
                            aovs.beauty.clone()
                        };
                        if beauty.len() != aovs.beauty.len()
                            || beauty.iter().flatten().any(|v| !v.is_finite())
                        {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Failed {
                                    render_id: id,
                                    error: RenderError {
                                        code: RenderErrorCode::NeuralFailure,
                                        message: "invalid beauty output".into(),
                                    },
                                },
                                output: None,
                            });
                        } else if worker_token.is_cancelled() {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Cancelled { render_id: id },
                                output: None,
                            });
                        } else {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Completed { render_id: id },
                                output: Some(RenderOutput { aovs, beauty }),
                            });
                        }
                    }
                    Err(ControlledRenderError::Cancelled) => {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Cancelled { render_id: id },
                            output: None,
                        });
                    }
                    Err(ControlledRenderError::Failed(error)) => {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Failed {
                                render_id: id,
                                error,
                            },
                            output: None,
                        });
                    }
                }
            })
            .map_err(|e| internal(&format!("could not spawn render worker: {e}")))?;
        jobs.insert(
            render_id,
            ActiveJob {
                token,
                worker: Some(worker),
            },
        );
        Ok(rx)
    }

    /// Signals the matching token without waiting for worker completion.
    pub fn cancel(&self, id: &RenderId) -> Result<(), RenderError> {
        let jobs = self
            .jobs
            .lock()
            .map_err(|_| internal("job registry poisoned"))?;
        let job = jobs.get(id).ok_or_else(|| RenderError {
            code: RenderErrorCode::InvalidRequest,
            message: "render id is not active".into(),
        })?;
        job.token.cancel();
        Ok(())
    }

    /// Waits for all workers after signalling cancellation. No mutex is held during joins.
    pub fn shutdown(&self) -> Result<(), RenderError> {
        let workers = {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| internal("job registry poisoned"))?;
            jobs.values().for_each(|job| job.token.cancel());
            jobs.drain()
                .filter_map(|(_, mut job)| job.worker.take())
                .collect::<Vec<_>>()
        };
        for worker in workers {
            worker
                .join()
                .map_err(|_| internal("render worker panicked"))?;
        }
        Ok(())
    }
}

impl Drop for RenderJobManager {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Legacy synchronous protocol adapter. Its `start` remains blocking.
pub struct MockRenderer {
    jobs: RenderJobManager,
}
impl Default for MockRenderer {
    fn default() -> Self {
        Self {
            jobs: RenderJobManager::new(SceneRegistry::default()),
        }
    }
}
impl MockRenderer {
    pub fn with_scenes(scenes: SceneRegistry) -> Self {
        Self {
            jobs: RenderJobManager::new(scenes),
        }
    }
}
impl RendererBackend for MockRenderer {
    fn start(
        &mut self,
        request: RenderRequest,
        emit: &mut dyn FnMut(RenderEvent),
    ) -> Result<(), RenderError> {
        let events = self.jobs.submit(request)?;
        for message in events {
            let terminal = matches!(
                message.event,
                RenderEvent::Completed { .. }
                    | RenderEvent::Cancelled { .. }
                    | RenderEvent::Failed { .. }
            );
            emit(message.event);
            if terminal {
                return Ok(());
            }
        }
        Ok(())
    }
    fn cancel(&mut self, render_id: &RenderId) -> Result<(), RenderError> {
        self.jobs.cancel(render_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use path_tracer::ControlledRenderError;
    use protocol::RenderSettings;
    use scene_graph::contracts::CameraId;
    use std::time::Duration;

    fn request(id: &str, scene_id: &str, denoise: bool, width: u32, height: u32) -> RenderRequest {
        RenderRequest {
            render_id: RenderId(id.into()),
            scene_id: SceneId(scene_id.into()),
            camera_id: CameraId("camera".into()),
            settings: RenderSettings {
                width,
                height,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise,
                upscale: false,
            },
        }
    }

    enum ControlledResult {
        Success,
        CooperativeCancel,
        OperationalError,
    }

    struct ControlledPipeline {
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
        outcome: ControlledResult,
        denoise_error: bool,
    }

    impl JobPipeline for ControlledPipeline {
        fn render(
            &self,
            _scene: &Scene,
            _request: &RenderRequest,
            token: &CancellationToken,
            _progress: &mut dyn FnMut(EngineProgress),
        ) -> Result<Aovs, ControlledRenderError> {
            self.started.send(()).unwrap();
            self.release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .expect("test did not release controlled renderer");
            match self.outcome {
                ControlledResult::Success if !token.is_cancelled() => Ok(one_pixel_aovs()),
                ControlledResult::Success => Err(ControlledRenderError::Cancelled),
                ControlledResult::CooperativeCancel => {
                    assert!(token.is_cancelled());
                    Err(ControlledRenderError::Cancelled)
                }
                ControlledResult::OperationalError => Err(ControlledRenderError::Failed(internal(
                    "injected renderer failure",
                ))),
            }
        }

        fn denoise(&self, aovs: &Aovs) -> Result<Vec<[f32; 4]>, String> {
            if self.denoise_error {
                Err("injected denoiser validation failure".into())
            } else {
                Ok(aovs.beauty.clone())
            }
        }
    }

    fn one_pixel_aovs() -> Aovs {
        Aovs {
            width: 1,
            height: 1,
            beauty: vec![[0.2, 0.3, 0.4, 1.0]],
            albedo: vec![[0.5, 0.5, 0.5, 1.0]],
            normal: vec![[0.0, 0.0, 1.0, 1.0]],
        }
    }

    fn controlled_pipeline(
        outcome: ControlledResult,
        denoise_error: bool,
    ) -> (
        Arc<ControlledPipeline>,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        (
            Arc::new(ControlledPipeline {
                started: started_tx,
                release: Mutex::new(release_rx),
                outcome,
                denoise_error,
            }),
            started_rx,
            release_tx,
        )
    }

    fn manager_with_scene() -> RenderJobManager {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        RenderJobManager::new(scenes)
    }

    #[test]
    fn registry_requires_explicit_valid_scene() {
        let registry = SceneRegistry::default();
        let id = SceneId("room".into());
        assert!(matches!(
            registry.get(&id),
            Err(RenderError {
                code: RenderErrorCode::SceneUnavailable,
                ..
            })
        ));
        registry.register(id.clone(), Scene::cornell()).unwrap();
        assert!(registry.get(&id).is_ok());
        assert!(registry.remove(&id).unwrap());
    }

    #[test]
    fn manager_runs_complete_pipeline_with_and_without_denoising() {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("room".into()), Scene::cornell())
            .unwrap();
        let manager = RenderJobManager::new(scenes);
        for (id, denoise) in [("raw", false), ("clean", true)] {
            let rx = manager.submit(request(id, "room", denoise, 4, 3)).unwrap();
            let mut progress = 0;
            let mut last_fraction = 0.0;
            let mut terminal = 0;
            let mut output = None;
            for msg in rx {
                match msg.event {
                    RenderEvent::Progress {
                        render_id,
                        progress: p,
                    } => {
                        assert_eq!(render_id, RenderId(id.into()));
                        assert!((0.0..=1.0).contains(&p.fraction));
                        assert!(p.fraction >= last_fraction);
                        assert_eq!(p.total_units, 3);
                        last_fraction = p.fraction;
                        progress += 1;
                    }
                    RenderEvent::Completed { .. } => {
                        terminal += 1;
                        output = msg.output;
                        break;
                    }
                    RenderEvent::Failed { error, .. } => panic!("{error:?}"),
                    _ => {}
                }
            }
            assert!(progress > 0);
            assert_eq!(terminal, 1);
            let output = output.unwrap();
            assert_eq!(output.aovs.beauty.len(), 12);
            assert_eq!(output.beauty, output.aovs.beauty);
        }
        manager.shutdown().unwrap();
    }

    #[test]
    fn manager_rejects_missing_and_duplicate_ids() {
        let manager = RenderJobManager::new(SceneRegistry::default());
        assert!(matches!(
            manager.submit(request("missing", "absent", false, 1, 1)),
            Err(RenderError {
                code: RenderErrorCode::SceneUnavailable,
                ..
            })
        ));
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        let manager = RenderJobManager::new(scenes);
        let _rx = manager.submit(request("same", "s", false, 1, 1)).unwrap();
        assert!(matches!(
            manager.submit(request("same", "s", false, 1, 1)),
            Err(RenderError {
                code: RenderErrorCode::InvalidRequest,
                ..
            })
        ));
        manager.shutdown().unwrap();
    }

    #[test]
    fn manager_reports_invalid_settings_as_single_failure() {
        let manager = manager_with_scene();
        let rx = manager
            .submit(request("invalid", "s", false, 0, 2))
            .unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        assert_eq!(
            messages
                .iter()
                .filter(|message| matches!(
                    message.event,
                    RenderEvent::Failed { .. }
                        | RenderEvent::Cancelled { .. }
                        | RenderEvent::Completed { .. }
                ))
                .count(),
            1
        );
        assert!(
            matches!(messages.last().map(|message| &message.event), Some(RenderEvent::Failed { error, .. }) if error.code == RenderErrorCode::InvalidSettings)
        );
        assert!(messages.last().unwrap().output.is_none());
        manager.shutdown().unwrap();
    }

    #[test]
    fn concurrent_jobs_keep_cancellation_and_events_independent() {
        let manager = manager_with_scene();
        let (cancel_pipeline, cancel_started, cancel_release) =
            controlled_pipeline(ControlledResult::CooperativeCancel, false);
        let (ok_pipeline, ok_started, ok_release) =
            controlled_pipeline(ControlledResult::Success, false);
        let cancelled = manager
            .submit_with_pipeline(request("job-cancel", "s", false, 1, 1), cancel_pipeline)
            .unwrap();
        let completed = manager
            .submit_with_pipeline(request("job-ok", "s", false, 1, 1), ok_pipeline)
            .unwrap();
        cancel_started.recv_timeout(Duration::from_secs(2)).unwrap();
        ok_started.recv_timeout(Duration::from_secs(2)).unwrap();
        manager.cancel(&RenderId("job-cancel".into())).unwrap();
        cancel_release.send(()).unwrap();
        ok_release.send(()).unwrap();
        let cancelled_messages = cancelled.iter().collect::<Vec<_>>();
        let completed_messages = completed.iter().collect::<Vec<_>>();
        assert!(
            matches!(cancelled_messages.last().map(|message| &message.event), Some(RenderEvent::Cancelled { render_id }) if render_id == &RenderId("job-cancel".into()))
        );
        assert!(cancelled_messages.last().unwrap().output.is_none());
        assert!(
            matches!(completed_messages.last().map(|message| &message.event), Some(RenderEvent::Completed { render_id }) if render_id == &RenderId("job-ok".into()))
        );
        assert!(completed_messages.last().unwrap().output.is_some());
        manager.shutdown().unwrap();
    }

    #[test]
    fn controlled_cancellation_has_no_partial_result_or_duplicate_terminal() {
        let manager = manager_with_scene();
        let (pipeline, started, release) =
            controlled_pipeline(ControlledResult::CooperativeCancel, false);
        let rx = manager
            .submit_with_pipeline(request("cancel", "s", false, 1, 1), pipeline)
            .unwrap();
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        manager.cancel(&RenderId("cancel".into())).unwrap();
        release.send(()).unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        let terminals = messages
            .iter()
            .filter(|message| {
                matches!(
                    message.event,
                    RenderEvent::Cancelled { .. }
                        | RenderEvent::Failed { .. }
                        | RenderEvent::Completed { .. }
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(terminals.len(), 1);
        assert!(matches!(terminals[0].event, RenderEvent::Cancelled { .. }));
        assert!(terminals[0].output.is_none());
        manager.shutdown().unwrap();
    }

    #[test]
    fn injected_renderer_and_denoiser_failures_remain_failures() {
        let manager = manager_with_scene();
        let (pipeline, started, release) =
            controlled_pipeline(ControlledResult::OperationalError, false);
        let rx = manager
            .submit_with_pipeline(request("renderer-fail", "s", false, 1, 1), pipeline)
            .unwrap();
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        release.send(()).unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        assert!(
            matches!(messages.last().map(|message| &message.event), Some(RenderEvent::Failed { error, .. }) if error.message == "injected renderer failure")
        );
        assert!(messages.last().unwrap().output.is_none());

        let (pipeline, started, release) = controlled_pipeline(ControlledResult::Success, true);
        let rx = manager
            .submit_with_pipeline(request("denoiser-fail", "s", true, 1, 1), pipeline)
            .unwrap();
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        release.send(()).unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        assert!(
            matches!(messages.last().map(|message| &message.event), Some(RenderEvent::Failed { error, .. }) if error.code == RenderErrorCode::NeuralFailure)
        );
        assert!(messages.last().unwrap().output.is_none());
        manager.shutdown().unwrap();
    }

    #[test]
    fn operational_internal_error_near_cancel_is_not_relabelled_cancelled() {
        let manager = manager_with_scene();
        let (pipeline, started, release) =
            controlled_pipeline(ControlledResult::OperationalError, false);
        let rx = manager
            .submit_with_pipeline(request("race", "s", false, 1, 1), pipeline)
            .unwrap();
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        manager.cancel(&RenderId("race".into())).unwrap();
        release.send(()).unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        assert_eq!(
            messages
                .iter()
                .filter(|message| matches!(
                    message.event,
                    RenderEvent::Cancelled { .. }
                        | RenderEvent::Failed { .. }
                        | RenderEvent::Completed { .. }
                ))
                .count(),
            1
        );
        assert!(
            matches!(messages.last().map(|message| &message.event), Some(RenderEvent::Failed { error, .. }) if error.code == RenderErrorCode::InternalError)
        );
        manager.shutdown().unwrap();
    }

    #[test]
    fn shutdown_cancels_and_joins_active_worker_once() {
        let manager = Arc::new(manager_with_scene());
        let (pipeline, started, release) =
            controlled_pipeline(ControlledResult::CooperativeCancel, false);
        let rx = manager
            .submit_with_pipeline(request("shutdown", "s", false, 1, 1), pipeline)
            .unwrap();
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let shutdown_manager = Arc::clone(&manager);
        let (joined_tx, joined_rx) = mpsc::channel();
        let shutdown = thread::spawn(move || joined_tx.send(shutdown_manager.shutdown()).unwrap());
        // Once the job is no longer addressable, shutdown has drained it and
        // the token was signalled before the join. Bound the handshake defensively.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while manager.cancel(&RenderId("shutdown".into())).is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "shutdown did not drain active job"
            );
            thread::yield_now();
        }
        release.send(()).unwrap();
        joined_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        shutdown.join().unwrap();
        let messages = rx.iter().collect::<Vec<_>>();
        assert_eq!(
            messages
                .iter()
                .filter(|message| matches!(
                    message.event,
                    RenderEvent::Cancelled { .. }
                        | RenderEvent::Failed { .. }
                        | RenderEvent::Completed { .. }
                ))
                .count(),
            1
        );
    }

    #[test]
    fn legacy_start_is_synchronous_and_emits_one_terminal() {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        let mut renderer = MockRenderer::with_scenes(scenes);
        let mut events = Vec::new();
        renderer
            .start(request("legacy", "s", false, 2, 2), &mut |e| events.push(e))
            .unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(
                    e,
                    RenderEvent::Completed { .. }
                        | RenderEvent::Cancelled { .. }
                        | RenderEvent::Failed { .. }
                ))
                .count(),
            1
        );
    }
}
