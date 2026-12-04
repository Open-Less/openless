//! Desktop-only, owner-pinned logind delay lease. Waiting concerns native stream
//! destructors, never ASR/models/wallets. Always releases by a bounded deadline.
use super::*;
use std::os::fd::{FromRawFd,IntoRawFd,OwnedFd};
pub(super) struct SleepDelay { fd:Option<OwnedFd>,budget:Duration,sleeping:bool }
fn budget(max_usec:Option<u64>)->Duration{
    Duration::from_micros(max_usec.map(|value|value.saturating_sub(250_000)).unwrap_or(500_000).min(2_000_000))
}
fn acquire(connection:&SyncConnection,owner:&str)->Option<OwnedFd>{
    let reply:Result<(dbus::arg::OwnedFd,),_>=connection.with_proxy(owner,"/org/freedesktop/login1",Duration::from_millis(300))
        .method_call("org.freedesktop.login1.Manager","Inhibit",("sleep","OpenLess","Close native audio capture","delay"));
    reply.ok().map(|(fd,)|unsafe{OwnedFd::from_raw_fd(fd.into_raw_fd())})
}
impl SleepDelay {
    pub(super) fn new(connection:&SyncConnection,owner:&str)->Self{
        let max=connection.with_proxy(owner,"/org/freedesktop/login1",Duration::from_millis(300)).get::<u64>("org.freedesktop.login1.Manager","InhibitDelayMaxUSec").ok();
        Self{fd:acquire(connection,owner),budget:budget(max),sleeping:false}
    }
    fn release_with(&mut self,wait:impl FnOnce(Duration)->bool)->bool{
        let closed=wait(self.budget);self.fd.take();closed
    }
    pub(super) fn event(&mut self,event:SessionEvent,connection:&SyncConnection,owner:&str,notify:&mut impl FnMut(SessionEvent)){
        let sleeping=match event{SessionEvent::Sleep(value)=>Some(value),SessionEvent::Snapshot{sleeping,..}|SessionEvent::Rebound{sleeping,..}=>Some(sleeping),_=>None};
        if sleeping==Some(true)&&!self.sleeping{
            self.sleeping=true;
            fence_capture(true); // Admission closes before scheduling cleanup.
            notify(event);
            let closed=self.release_with(wait_for_capture_close);
            if !closed{log::warn!("[login1] native capture close acknowledgement timed out; capture remains fenced");}
        }else{
            if sleeping==Some(false)&&self.sleeping{self.sleeping=false;self.fd=acquire(connection,owner);}
            notify(event);
        }
    }
}
#[cfg(test)] mod tests{
    use super::*;use std::{io::Read,os::unix::net::UnixStream,time::Instant};
    #[test]fn fd_is_held_through_close_confirmation_and_released_on_timeout(){
        let (mut reader,writer)=UnixStream::pair().unwrap();reader.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        let mut delay=SleepDelay{fd:Some(writer.into()),budget:Duration::from_millis(30),sleeping:true};
        let mut gate=CaptureFence::default();let stop=Arc::new(AtomicBool::new(false));let guard=gate.admit(&stop).unwrap();gate.set_blocked(true);
        let states:Vec<_>=gate.streams.iter().filter_map(Weak::upgrade).collect();let start=Instant::now();
        assert!(!delay.release_with(|duration|{let mut byte=[0];assert!(reader.read(&mut byte).is_err());wait_closed(states,duration)}));
        assert!(start.elapsed()<Duration::from_secs(1));assert!(delay.fd.is_none());assert_eq!(reader.read(&mut [0]).unwrap(),0);
        assert!(stop.load(Ordering::Acquire));drop(guard);
    }
    #[test]fn stop_flag_is_not_a_close_ack_and_real_guard_drop_wakes_waiters(){
        let mut gate=CaptureFence::default();let stop=Arc::new(AtomicBool::new(false));let guard=gate.admit(&stop).unwrap();gate.set_blocked(true);
        let states:Vec<_>=gate.streams.iter().filter_map(Weak::upgrade).collect();assert!(!wait_closed(states.clone(),Duration::ZERO));
        let (release,ready)=std::sync::mpsc::channel();let thread=std::thread::spawn(move||{ready.recv().unwrap();drop(guard);});
        release.send(()).unwrap();assert!(wait_closed(states,Duration::from_secs(1)));thread.join().unwrap();
        gate.set_blocked(false);assert!(stop.load(Ordering::Acquire));
    }
    #[test]fn budget_leaves_server_margin_and_never_exceeds_two_seconds(){
        assert_eq!(budget(Some(5_000_000)),Duration::from_secs(2));assert_eq!(budget(Some(1_000_000)),Duration::from_millis(750));
        assert_eq!(budget(Some(100_000)),Duration::ZERO);assert_eq!(budget(None),Duration::from_millis(500));
    }
}
