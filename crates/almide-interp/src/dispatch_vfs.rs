impl<'a> Interpreter<'a> {
    fn vfs_path_arg(&mut self, func: &str, arg: Option<&Value>) -> Result<String, Flow> {
        let Some(v) = arg else {
            return Err(Flow::Unsupported(format!("prim.{func} with no path argument")));
        };
        match self.coerce_block_str(v.clone()) {
            Value::Str(s) => Ok(s.to_string()),
            other => Err(Flow::Unsupported(format!(
                "prim.{func} with a {} path (no faithful String)",
                other.type_name()
            ))),
        }
    }

    fn vfs_bytes_arg(&mut self, func: &str, arg: Option<&Value>) -> Result<Vec<u8>, Flow> {
        use crate::heap::BlockKind;
        match arg {
            Some(Value::Str(s)) => Ok(s.as_bytes().to_vec()),
            Some(Value::Int(i)) => {
                let block = u32::try_from(*i).ok().and_then(|a| self.heap.block_bytes(a));
                match block {
                    Some((bytes, BlockKind::Str | BlockKind::Bytes)) => Ok(bytes),
                    _ => Err(Flow::Unsupported(format!(
                        "prim.{func} with a non-block Int content (no faithful bytes)"
                    ))),
                }
            }
            Some(other) => Err(Flow::Unsupported(format!(
                "prim.{func} with a {} content (no faithful bytes)",
                other.type_name()
            ))),
            None => Err(Flow::Unsupported(format!("prim.{func} with no content argument"))),
        }
    }

    fn fs_prim_err(func: &str, operands: &str, e: String) -> String {
        let call = match func {
            "read_text_file" => "fs.read_text",
            "read_bytes_file" => "fs.read_bytes",
            "write_text_file" => "fs.write_text",
            "read_dir" => "fs.list_dir",
            "rename" => "fs.rename",
            "make_dir" => "fs.mkdir_p",
            "remove_all" => "fs.remove_all",
            other => other,
        };
        format!("{call}({operands}): {e}")
    }

    fn fold_lines_family_twin(func: Sym, args: &[Value]) -> Option<Sym> {
        let init_idx = match func.as_str() {
            "fold_lines" => 1,
            "fold_lines_chunked" => 2,
            "fold_lines_range" => 3,
            _ => return None,
        };
        let suffix = match args.get(init_idx)? {
            Value::Int(_) => "_i",
            Value::Str(_) => "_s",
            Value::List(_) => "_ls",
            Value::Map(_) => "_msi",
            _ => return None,
        };
        Some(almide_base::intern::sym(&format!("{}{}", func.as_str(), suffix)))
    }

    fn fs_floor_err(&mut self, func: &str, head: usize, args: &[Value], path: &str, e: String) -> Result<String, Flow> {
        let q = almide_base::err_text::almide_rt_errtext_quote;
        if !func.ends_with("_as") && !func.ends_with("_as_pair") {
            return Ok(Self::fs_prim_err(func, &q(path), e));
        }
        let call = self.vfs_path_arg(func, args.get(head))?;
        let operands = if func.ends_with("_as_pair") {
            let first = self.vfs_path_arg(func, args.get(head + 1))?;
            let second = self.vfs_path_arg(func, args.get(head + 2))?;
            format!("{}, {}", q(&first), q(&second))
        } else {
            q(path)
        };
        Ok(format!("{call}({operands}): {e}"))
    }

    fn vfs_prim(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        match func {
            "read_text_file" | "read_text_file_as" | "read_text_file_as_pair" => {
                let path = match self.vfs_path_arg(func, args.first()) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                Some(Flow::val(match crate::vfs::read_text(&self.vfs, &path) {
                    Ok(s) => Value::Result(Ok(Box::new(Value::str(s)))),
                    Err(e) => match self.fs_floor_err(func, 1, args, &path, e) {
                        Ok(m) => Value::Result(Err(Box::new(Value::str(m)))),
                        Err(f) => return Some(f),
                    },
                }))
            }
            "write_text_file" | "write_text_file_as" | "write_text_file_as_pair" => {
                let path = match self.vfs_path_arg(func, args.first()) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                let content = match self.vfs_bytes_arg(func, args.get(1)) {
                    Ok(b) => b,
                    Err(f) => return Some(f),
                };
                Some(Flow::val(match crate::vfs::write_bytes(&mut self.vfs, &path, &content) {
                    Ok(()) => Value::Result(Ok(Box::new(Value::Unit))),
                    Err(e) => match self.fs_floor_err(func, 2, args, &path, e) {
                        Ok(m) => Value::Result(Err(Box::new(Value::str(m)))),
                        Err(f) => return Some(f),
                    },
                }))
            }
            "read_bytes_file" | "read_bytes_file_as" => {
                let path = match self.vfs_path_arg(func, args.first()) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                Some(Flow::val(match crate::vfs::read_bytes(&self.vfs, &path) {
                    Ok(b) => Value::Result(Ok(Box::new(Value::List(std::rc::Rc::new(
                        b.into_iter().map(|x| Value::Int(x as i64)).collect(),
                    ))))),
                    Err(e) => match self.fs_floor_err(func, 1, args, &path, e) {
                        Ok(m) => Value::Result(Err(Box::new(Value::str(m)))),
                        Err(f) => return Some(f),
                    },
                }))
            }
            "path_filestat" | "path_filestat_nofollow" => {
                let Some(Value::Int(buf)) = args.first() else {
                    return Some(Flow::Unsupported(
                        "prim.path_filestat with a non-address buffer".into(),
                    ));
                };
                let path = match self.vfs_path_arg(func, args.get(1)) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                let Ok(base) = u32::try_from(*buf) else {
                    return Some(Flow::Unsupported("prim.path_filestat with a negative buffer".into()));
                };
                let statted = if func == "path_filestat" {
                    crate::vfs::stat(&self.vfs, &path)
                } else {
                    crate::vfs::stat_nofollow(&self.vfs, &path)
                };
                let Some(st) = statted else {
                    return Some(Flow::val(Value::Int(44)));
                };
                let stores = [
                    (0u32, 8u32, st.dev),
                    (8, 8, st.ino),
                    (16, 1, st.ftype as i64),
                    (32, 8, st.size as i64),
                    (48, 8, st.mtime_ns),
                    (56, 8, st.ctime_ns),
                ];
                for (off, w, val) in stores {
                    if self.heap.store(base + off, w, val).is_none() {
                        return Some(Flow::Unsupported(
                            "prim.path_filestat outside this heap's arena".into(),
                        ));
                    }
                }
                Some(Flow::val(Value::Int(0)))
            }
            "read_dir" | "read_dir_as" => {
                let path = match self.vfs_path_arg(func, args.first()) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                Some(Flow::val(match crate::vfs::read_dir(&self.vfs, &path) {
                    Ok(names) => Value::Result(Ok(Box::new(Value::List(std::rc::Rc::new(
                        names.into_iter().map(Value::str).collect(),
                    ))))),
                    Err(e) => match self.fs_floor_err(func, 1, args, &path, e) {
                        Ok(m) => Value::Result(Err(Box::new(Value::str(m)))),
                        Err(f) => return Some(f),
                    },
                }))
            }
            "rename" => {
                let src = match self.vfs_path_arg(func, args.first()) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                let dst = match self.vfs_path_arg(func, args.get(1)) {
                    Ok(p) => p,
                    Err(f) => return Some(f),
                };
                Some(match crate::vfs::rename(&mut self.vfs, &src, &dst) {
                    crate::vfs::RenameOutcome::Renamed => {
                        Flow::val(Value::Result(Ok(Box::new(Value::Unit))))
                    }
                    crate::vfs::RenameOutcome::Failed(e) => {
                        Flow::val(Value::Result(Err(Box::new(Value::str(Self::fs_prim_err(
                            func,
                            &format!(
                                "{}, {}",
                                almide_base::err_text::almide_rt_errtext_quote(&src),
                                almide_base::err_text::almide_rt_errtext_quote(&dst)
                            ),
                            e,
                        ))))))
                    }
                    crate::vfs::RenameOutcome::HostOnly => Flow::Unsupported(
                        "prim.rename of a host-only path (the overlay is read-only toward the host)"
                            .into(),
                    ),
                })
            }
            "make_dir" | "make_dir_as" => {
                let Some(Value::Str(path)) = args.first() else {
                    return Some(Flow::Abort("internal: prim.make_dir expects a String".into()));
                };
                let path = path.to_string();
                Some(Flow::val(match crate::vfs::make_dir(&mut self.vfs, &path) {
                    Ok(()) => Value::Result(Ok(Box::new(Value::Unit))),
                    Err(e) => match self.fs_floor_err(func, 1, args, &path, e) {
                        Ok(m) => Value::Result(Err(Box::new(Value::str(m)))),
                        Err(f) => return Some(f),
                    },
                }))
            }
            "path_exists" => {
                let Some(Value::Str(path)) = args.first() else {
                    return Some(Flow::Abort("internal: prim.path_exists expects a String".into()));
                };
                Some(Flow::val(Value::Bool(crate::vfs::exists(&self.vfs, path))))
            }
            "remove_all" | "remove_all_as" => {
                let Some(Value::Str(path)) = args.first() else {
                    return Some(Flow::Abort("internal: prim.remove_all expects a String".into()));
                };
                let path = path.to_string();
                Some(match crate::vfs::remove_all(&mut self.vfs, &path) {
                    crate::vfs::RemoveOutcome::Removed => {
                        Flow::val(Value::Result(Ok(Box::new(Value::Unit))))
                    }
                    crate::vfs::RemoveOutcome::HostOnly => Flow::Unsupported(
                        "prim.remove_all on a host path (the overlay is read-only toward the real fs)".into(),
                    ),
                    crate::vfs::RemoveOutcome::Missing => {
                        let e = almide_base::fs_errno::ENOENT.text.to_string();
                        match self.fs_floor_err(func, 1, args, &path, e) {
                            Ok(m) => Flow::val(Value::Result(Err(Box::new(Value::str(m))))),
                            Err(f) => f,
                        }
                    }
                })
            }
            _ => None,
        }
    }

    fn state_stub_floor(&mut self, module: &str, func: &str, args: &[Value]) -> Option<Flow> {
        match (module, func) {
            ("fs", "append_bytes") => Some(self.fs_append_bytes(args)),
            ("fs", "stat") => Some(self.fs_stat(args)),
            ("uuid", "__v7_stamp") => Some(self.uuid_v7_stamp(args)),
            _ => None,
        }
    }

    fn fs_stat(&mut self, args: &[Value]) -> Flow {
        let path = match self.vfs_path_arg("stat", args.first()) {
            Ok(p) => p,
            Err(f) => return f,
        };
        let Some(st) = crate::vfs::stat(&self.vfs, &path) else {
            let q = almide_base::err_text::almide_rt_errtext_quote;
            let e = crate::vfs::stat_err(&self.vfs, &path);
            return Flow::val(Value::Result(Err(Box::new(Value::str(format!("fs.stat({}): {e}", q(&path)))))));
        };
        let sym = almide_base::intern::sym;
        let shape = [
            (sym("size"), Ty::Int),
            (sym("is_dir"), Ty::Bool),
            (sym("is_file"), Ty::Bool),
            (sym("modified"), Ty::Int),
            (sym("device"), Ty::Int),
            (sym("inode"), Ty::Int),
            (sym("modified_ns"), Ty::Int),
            (sym("changed_ns"), Ty::Int),
        ];
        let mut fields = vec![
            (shape[0].0, Value::Int(st.size as i64)),
            (shape[1].0, Value::Bool(st.ftype == 3)),
            (shape[2].0, Value::Bool(st.ftype == 4)),
            (shape[3].0, Value::Int(st.mtime_ns / 1_000_000_000)),
            (shape[4].0, Value::Int(st.dev)),
            (shape[5].0, Value::Int(st.ino)),
            (shape[6].0, Value::Int(st.mtime_ns)),
            (shape[7].0, Value::Int(st.ctime_ns)),
        ];
        let declared = self.named_records.lookup(&shape).map(|(decl, _)| (decl.name, decl.fields.iter().map(|(f, _)| *f).collect::<Vec<Sym>>()));
        let name = match declared {
            Some((name, order)) => {
                fields.sort_by_key(|(k, _)| order.iter().position(|f| f == k));
                Some(name)
            }
            None => {
                fields.sort_by_key(|(k, _)| *k);
                None
            }
        };
        Flow::val(Value::Result(Ok(Box::new(Value::Record { name, fields: Rc::new(fields) }))))
    }

    fn fs_append_bytes(&mut self, args: &[Value]) -> Flow {
        let path = match self.vfs_path_arg("append_bytes", args.first()) {
            Ok(p) => p,
            Err(f) => return f,
        };
        let data: Option<Vec<u8>> = match args.get(1) {
            Some(Value::List(xs)) => {
                xs.iter().map(|x| if let Value::Int(b) = x { u8::try_from(*b).ok() } else { None }).collect()
            }
            _ => None,
        };
        let Some(data) = data else {
            return Flow::Unsupported("fs.append_bytes with a content that is not a byte list".into());
        };
        let q = almide_base::err_text::almide_rt_errtext_quote;
        Flow::val(Value::Result(match crate::vfs::append_bytes(&mut self.vfs, &path, &data) {
            Ok(()) => Ok(Box::new(Value::Unit)),
            Err(e) => Err(Box::new(Value::str(format!("fs.append_bytes({}): {e}", q(&path))))),
        }))
    }

    fn uuid_v7_stamp(&mut self, args: &[Value]) -> Flow {
        let Some(Value::Int(ms)) = args.first() else {
            return Flow::Abort("internal: uuid.__v7_stamp expects an Int".into());
        };
        let fresh = (*ms).clamp(0, (1 << 48) - 1) * 4096;
        let last = self.v7_last.get();
        let next = if fresh > last { fresh } else { last.saturating_add(1) };
        self.v7_last.set(next);
        Flow::val(Value::Int(next))
    }
}
