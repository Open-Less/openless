use super::*;
use openless_sync_contract::*;
use openless_values::*;
use serde_json::json;

pub(super) fn error(e: Failure) -> SyncError {
    match e {
        Failure::Sync(e) => e,
        Failure::Invalid => SyncError::InvalidData,
        Failure::Conflict(_) => SyncError::Conflict,
        Failure::Missing => SyncError::Missing,
        _ => SyncError::Storage,
    }
}
pub(super) fn scope(s: &Scope) -> u8 {
    match s {
        Scope::Core => 0,
        Scope::History => 1,
        Scope::Credentials => 2,
    }
}
pub(super) fn scopes(value: &Value) -> Db<Scopes> {
    parse::<Vec<u8>>(value)?
        .into_iter()
        .map(|n| match n {
            0 => Ok(Scope::Core),
            1 => Ok(Scope::History),
            2 => Ok(Scope::Credentials),
            _ => Err(Failure::Invalid),
        })
        .collect()
}
pub(super) fn tags(s: &Scopes) -> Vec<u8> {
    s.iter().map(scope).collect()
}
pub(super) fn load(db: &Connection) -> Db<(Revision, SyncSettings)> {
    let s: Option<String> = db.query_row("SELECT consent FROM profile", [], |r| r.get(0))?;
    let Some(s) = s else {
        return Ok((Revision(0), SyncSettings::Disconnected));
    };
    let (revision, status, p): (u64, u8, Value) = serde_json::from_str(&s)?;
    let settings = if status == 0 {
        SyncSettings::Disconnected
    } else {
        let destination = if p["webdav"].is_null() {
            Destination::Official
        } else {
            let (endpoint, account): (String, String) = parse(&p["webdav"])?;
            if !valid_endpoint(&endpoint, true) {
                return Err(Failure::Invalid);
            }
            Destination::WebDav {
                endpoint,
                account: CredentialRef(account),
            }
        };
        let proposal = DisclosureProposal {
            revision: Revision(parse(&p["revision"])?),
            disclosure: Revision(parse(&p["disclosure"])?),
            config: SyncConfig {
                destination,
                scopes: scopes(&p["scopes"])?,
            },
        };
        match status {
            1 => SyncSettings::Pending(proposal),
            2 => SyncSettings::Accepted(Consent(proposal)),
            _ => return Err(Failure::Invalid),
        }
    };
    Ok((Revision(revision), settings))
}
impl SyncPreferences for Storage {
    fn load(&self) -> BoxFuture<'_, Result<(Revision, SyncSettings), SyncError>> {
        Box::pin(async { self.read_db(load).map_err(error) })
    }
    fn save(
        &self,
        expected: Revision,
        settings: SyncSettings,
    ) -> BoxFuture<'_, Result<Revision, SyncError>> {
        Box::pin(async move {
            self.write_db(|db|{
        let (old,state)=load(db)?;
        let rev=check_revision(expected.0,old.0)?;
        // A new endpoint requires a separately staged account. Never rebind
        // the active credential, even if this is a valid revision.
        if let SyncSettings::Pending(candidate)=&settings
            && let Destination::WebDav{endpoint,account}=&candidate.config.destination
            && let SyncSettings::Pending(prior)|SyncSettings::Accepted(Consent(prior))=&state
            && let Destination::WebDav{endpoint:old,account:key}=&prior.config.destination
            && key==account && endpoint!=old {
                return Err(Failure::Invalid);
        }
        let (status,proposal)=match settings{
            SyncSettings::Disconnected=>(0,None),
            SyncSettings::Pending(p)=>(1,Some(p)),
            SyncSettings::Accepted(Consent(p))=>{
                if !matches!(state,SyncSettings::Pending(prior) if prior==p){return Err(Failure::Sync(SyncError::Conflict))}
                (2,Some(p))
            }
        };
        let value=if let Some(p)=proposal{
            let webdav=match p.config.destination{
                Destination::Official=>None,
                Destination::WebDav{endpoint,account}=>{
                    if !valid_endpoint(&endpoint,true)||account.0.is_empty(){return Err(Failure::Invalid)}
                    Some((endpoint,account.0))
                }
            };
            json!({"webdav":webdav,"revision":p.revision.0,"disclosure":p.disclosure.0,"scopes":tags(&p.config.scopes)})
        }else{Value::Null};
        db.execute("UPDATE profile SET consent=?",[serde_json::to_string(&(rev,status,value))?])?;
        Ok(Revision(rev))
    }).map_err(error)
        })
    }
}

pub(super) fn disconnect(db: &Connection) -> Db<()> {
    let (revision, state) = load(db)?;
    if !matches!(state, SyncSettings::Disconnected) {
        let rev = revision.0.checked_add(1).ok_or(Failure::Invalid)?;
        db.execute(
            "UPDATE profile SET consent=?",
            [serde_json::to_string(&(rev, 0, Value::Null))?],
        )?;
    }
    Ok(())
}
