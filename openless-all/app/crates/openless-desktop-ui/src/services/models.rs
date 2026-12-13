use super::{items,string,ASR,STATUS};
use crate::{ui as design,View};
use egui::Ui;
use serde_json::{json,Value};

const CATALOG:&str="desktop_model_catalog";
const SHERPA:&str="models.sherpa";
const FOUNDRY:&str="models.foundry";
const LINUX:bool=cfg!(target_os="linux");
const LINUX_SETTINGS:&str="local_asr_get_settings";
const LINUX_STATUS:&str="sherpa_onnx_asr_status";
const REFRESH:&[&str]=&[SHERPA,FOUNDRY,LINUX_SETTINGS,LINUX_STATUS,ASR,STATUS,"get_settings_snapshot"];
const DOWNLOAD:&str=if LINUX {"sherpa_onnx_asr_download_model"} else {"desktop_model_download"};
const CANCEL:&str=if LINUX {"sherpa_onnx_asr_cancel_download"} else {"desktop_model_cancel"};
const ACTION:&str="desktop_model_action";

pub(super) fn supported(view:&View<'_>)->bool {
    !cfg!(target_os="macos") && view.data("get_platform_capabilities")["supportsLocalAsr"]==true
}

#[derive(Default)]
pub(super) struct Models {
    foundry:bool,
    downloading:Option<(bool,String)>,
    pending:Option<&'static str>,
    refresh_at:f64,
}

fn runtime(foundry:bool)->&'static str { if foundry {"foundry"} else {"sherpa_onnx"} }
fn key(foundry:bool)->&'static str { if foundry {FOUNDRY} else {SHERPA} }

struct Catalog<'a> {
    rows:&'a Value,
    status:&'a Value,
    mirror:&'a str,
    root:&'a str,
}

fn catalog<'a>(view:&mut View<'a>,foundry:bool)->Catalog<'a> {
    if LINUX {
        view.read(LINUX_STATUS);
        view.read(LINUX_SETTINGS);
        view.query(SHERPA,"sherpa_onnx_asr_catalog",Value::Null);
        let settings=view.data(LINUX_SETTINGS);
        Catalog{ rows:view.data(SHERPA),status:view.data(LINUX_STATUS),mirror:string(settings,"mirror"),root:string(settings,"modelsRootDir") }
    } else {
        view.query(key(foundry),CATALOG,json!({"runtime":runtime(foundry)}));
        let data=view.data(key(foundry));
        Catalog{rows:&data["models"],status:&data["status"],mirror:string(data,"mirror"),root:string(data,"root")}
    }
}

fn command(action:&str)->&'static str {
    if !LINUX {return ACTION;}
    match action {
        "activate"=>"local_asr_activate",
        "mirror"=>"local_asr_set_mirror",
        "root"=>"local_asr_reveal_models_root",
        "language"=>"sherpa_onnx_asr_set_language_hint",
        "load"=>"sherpa_onnx_asr_prepare",
        "release"=>"sherpa_onnx_asr_release",
        "select"=>"sherpa_onnx_asr_set_model",
        "reveal"=>"sherpa_onnx_asr_reveal_model_dir",
        "delete"=>"sherpa_onnx_asr_delete_model",
        _=>unreachable!("unsupported Linux model operation"),
    }
}

fn action_args(foundry:bool,action:&str,alias:&str)->Value {
    if LINUX && action=="activate" {
        return json!({"request":{"target":{"runtime":"sherpa_onnx","modelId":alias},"providerId":"sherpa-onnx-local"}});
    }
    json!({"runtime":runtime(foundry),"action":action,"modelAlias":alias})
}

impl Models {
    fn busy(&self,view:&View<'_>)->bool {
        view.busy(DOWNLOAD)||view.busy(CANCEL)||view.busy(ACTION)||view.busy(command("delete"))||self.pending.is_some_and(|name|view.busy(name))
    }

    fn run(&mut self,view:&mut View<'_>,action:&str,alias:&str,options:Value) {
        let mut args=action_args(self.foundry,action,alias);
        if let Some(fields)=options.as_object(){args.as_object_mut().unwrap().extend(fields.clone());}
        let name=command(action);
        self.pending=Some(name);
        view.run(name,args,REFRESH);
    }

    pub(super) fn picker(&mut self,ui:&mut Ui,view:&mut View<'_>,foundry:bool)->bool {
        self.foundry=foundry;
        let data=catalog(view,foundry);
        let active=string(data.status,"activeModel");
        let installed:Vec<_>=items(data.rows).iter().filter(|row|row["cached"]==true).collect();
        design::panel(ui).show(ui,|ui| {
            ui.set_width(ui.available_width());
            ui.strong(view.t("localAsr.modelSelectTitle"));
            if view.loading(key(foundry)) {ui.spinner();}
            else if installed.is_empty(){ui.weak(view.t("localAsr.modelSelectEmpty"));}
            else {
                let selected=installed.iter().find(|row|row["alias"]==active).map_or(view.t("localAsr.modelSelectPlaceholder"),|row|string(row,"displayName"));
                ui.add_enabled_ui(!self.busy(view) && data.status["available"]==true,|ui| {
                    egui::ComboBox::from_id_salt("installed-asr-model").width(ui.available_width()).selected_text(selected).show_ui(ui,|ui| {
                        for row in installed {
                            let alias=string(row,"alias");
                            if ui.selectable_label(alias==active,string(row,"displayName")).clicked() && alias!=active {
                                self.run(view,"select",alias,Value::Null);
                            }
                        }
                    });
                });
            }
            ui.button(view.t("settings.providers.localAsrManage")).clicked()
        }).inner
    }

    pub(super) fn show(&mut self,ui:&mut Ui,view:&mut View<'_>) {
        ui.add_space(10.0);
        ui.strong(view.t("settings.advanced.localAsrTitle"));
        ui.weak(view.t("settings.advanced.localAsrWarningShort"));
        let mut fallback=view.prefs()["localAsrFallbackEnabled"]==true;
        if ui.add_enabled_ui(!view.busy("update_setting_fields"),|ui|design::toggle(ui,view.t("settings.advanced.localAsrFallbackLabel"),Some(view.t("settings.advanced.localAsrFallbackDesc")),&mut fallback)).inner {
            view.edit("/localAsrFallbackEnabled",json!(fallback));
        }
        if cfg!(windows) {
            design::segments(ui,|ui| {
                ui.selectable_value(&mut self.foundry,false,"sherpa-onnx");
                ui.selectable_value(&mut self.foundry,true,"Foundry Local Whisper");
            });
        }
        if !view.busy(DOWNLOAD) && self.downloading.take().is_some() {
            view.actions.invalidate.extend([SHERPA,FOUNDRY]);
            ui.ctx().request_repaint();
        }
        if let Some((foundry,alias))=&self.downloading {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(format!("{} · {alias}",view.t("localAsr.downloading")));
                if ui.add_enabled(!view.busy(CANCEL),egui::Button::new(view.t("localAsr.cancelDownload"))).clicked() {
                    view.run(CANCEL,json!({"runtime":runtime(*foundry),"modelAlias":alias}),REFRESH);
                }
            });
            if ui.ctx().time()>=self.refresh_at && !view.loading(key(*foundry)) {
                self.refresh_at=ui.ctx().time()+1.0;
                view.actions.invalidate.push(key(*foundry));
                ui.ctx().request_repaint();
            }
            ui.ctx().request_repaint_after_secs(0.5);
        }
        let data=catalog(view,self.foundry);
        let loading=view.loading(key(self.foundry)) || (LINUX && view.loading(LINUX_STATUS));
        ui.horizontal_wrapped(|ui| {
            if loading || self.pending.is_some_and(|name|view.busy(name)) {ui.spinner();}
            if ui.add_enabled(!loading,egui::Button::new(view.t("desktopGuide.recheck"))).clicked() {
                view.actions.invalidate.extend([SHERPA,FOUNDRY,LINUX_SETTINGS,LINUX_STATUS]);
                ui.ctx().request_repaint();
            }
            if let Some(error)=data.status["error"].as_str(){ui.weak(error);}
        });
        if !data.rows.is_array() || !data.status.is_object() {return;}
        if data.status["available"]==false {ui.weak(view.t("modal.serviceViews.unavailable"));}
        let active=string(data.status,"activeModel");
        let loaded=string(data.status,"loadedModelId");
        ui.add_enabled_ui(!self.busy(view) && !loading, |ui| {
            self.options(ui,view,&data);
            ui.horizontal_wrapped(|ui| {
                if loaded.is_empty() {ui.weak(view.t("localAsr.engineUnloaded"));}
                else {
                    ui.label(view.t("localAsr.engineLoaded").replace("{{model}}",loaded));
                    if ui.button(view.t("localAsr.releaseNow")).clicked() {self.run(view,"release",loaded,Value::Null);}
                }
            });
            ui.add_space(8.0);
            for row in items(data.rows) {
                let id=string(row,"alias");
                ui.push_id(id,|ui| {
                    design::panel(ui).show(ui,|ui| {
                        ui.set_width(ui.available_width());
                        let cached=row["cached"]==true;
                        let bytes=row["downloadedBytes"].as_u64().unwrap_or_default();
                        let size=row["fileSizeMb"].as_u64().unwrap_or_default();
                        let name=string(row,"displayName");
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(name);
                            if active==id {ui.label(view.t("localAsr.activeBadge"));}
                            ui.weak(view.t(if cached {"localAsr.downloadedBadge"} else {"localAsr.notDownloadedBadge"}));
                            if size>0 {ui.weak(view.t("localAsr.foundryApproxSizeMb").replace("{{mb}}",&size.to_string()));}
                        });
                        let languages=items(&row["languages"]).iter().filter_map(Value::as_str).collect::<Vec<_>>();
                        if !languages.is_empty(){ui.weak(languages.join(" · "));}
                        if !cached && bytes>0 {
                            let mb=bytes as f32/1048576.0;
                            if size>0 {ui.add(egui::ProgressBar::new((mb/size as f32).min(1.0)).text(format!("{mb:.1} / {size} MiB")));}
                            else {ui.weak(format!("{mb:.1} MiB"));}
                        }
                        let available=data.status["available"]==true;
                        ui.horizontal_wrapped(|ui| {
                            if cached {
                                if ui.add_enabled(available,egui::Button::new(view.t("localAsr.setActive"))).clicked() {self.run(view,"activate",id,Value::Null);}
                                if loaded!=id && ui.add_enabled(available,egui::Button::new(view.t("localAsr.loadNow"))).clicked() {self.run(view,"load",id,Value::Null);}
                            } else if ui.add_enabled(available,egui::Button::new(view.t(if bytes>0 {"localAsr.resume"} else {"localAsr.download"}))).clicked() {
                                let mirror=if data.mirror=="hf-mirror" {"hf-mirror"} else {"huggingface"};
                                self.downloading=Some((self.foundry,id.to_owned()));
                                view.run(DOWNLOAD,json!({"runtime":runtime(self.foundry),"modelAlias":id,"mirror":mirror}),REFRESH);
                            }
                            if cached || bytes>0 {
                                if ui.button(view.t("localAsr.revealDir")).clicked(){self.run(view,"reveal",id,Value::Null);}
                                if ui.add_enabled(loaded!=id,egui::Button::new(view.t("localAsr.delete"))).clicked() {
                                    view.confirm(view.t("localAsr.deleteConfirm").replace("{{name}}",name),command("delete"),action_args(self.foundry,"delete",id),REFRESH);
                                }
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }
        });
    }

    fn options(&mut self,ui:&mut Ui,view:&mut View<'_>,data:&Catalog<'_>) {
        let mut language=string(view.prefs(),if self.foundry {"foundryLocalAsrLanguageHint"} else {"sherpaOnnxLanguageHint"});
        let initial=language;
        ui.horizontal_wrapped(|ui| {
            ui.label(view.t("localAsr.foundryLanguageLabel"));
            for (value,label) in [("","localAsr.foundryLanguageAuto"),("zh","localAsr.foundryLanguageZh"),("en","localAsr.foundryLanguageEn"),("ja","localAsr.sherpaLanguageJa"),("ko","localAsr.sherpaLanguageKo"),("yue","localAsr.sherpaLanguageYue")] {
                if self.foundry && matches!(value,"ja"|"ko"|"yue"){continue;}
                ui.selectable_value(&mut language,value,view.t(label));
            }
        });
        if initial!=language {self.run(view,"language","",json!({"languageHint":language}));}
        if self.foundry {
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.foundryRuntimeSourceLabel"));
                for (value,label) in [("auto","localAsr.foundryRuntimeSourceAuto"),("nuget","localAsr.foundryRuntimeSourceNuget"),("ort-nightly","localAsr.foundryRuntimeSourceOrtNightly")] {
                    if ui.selectable_label(data.status["runtimeSource"]==value,view.t(label)).clicked() {self.run(view,"source","",json!({"source":value}));}
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.keepLoadedLabel"));
                for (seconds,label) in [(0,"localAsr.keepImmediate"),(60,"localAsr.keep1min"),(300,"localAsr.keep5min"),(1800,"localAsr.keep30min")] {
                    if ui.selectable_label(data.status["keepLoadedSecs"]==seconds,view.t(label)).clicked() {self.run(view,"keep","",json!({"seconds":seconds}));}
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.mirrorLabel"));
                for (value,label) in [("huggingface","localAsr.mirrorHuggingface"),("hf-mirror","localAsr.mirrorHfMirror")] {
                    if ui.selectable_label(data.mirror==value,view.t(label)).clicked(){self.run(view,"mirror","",json!({"mirror":value}));}
                }
            });
        }
        if !data.root.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(data.root);
                if ui.button(view.t("localAsr.storageReveal")).clicked(){self.run(view,"root","",Value::Null);}
            });
        }
    }
}
