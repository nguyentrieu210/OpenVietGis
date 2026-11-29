"""CPU-only fake-event tests for the queue's staging-slot lifecycle."""
import unittest
from shard_session import UploadQueue
class Event:
    def __init__(self,complete=False):
        self.complete=complete
    def query(self):
        return self.complete
    def synchronize(self):
        self.complete=True
class Stream:
    def __init__(self):
        self.closed=False
    def synchronize(self):
        self.closed=True
class Cuda:
    Stream=Stream
class Torch:
    cuda=Cuda()
class QueueTests(unittest.TestCase):
    def test_two_slots_and_demand_wait(self):
        q=UploadQueue(Torch())
        a,b=Event(),Event()
        q.slots=[(a,object()),(b,object())]
        self.assertFalse(q.available(False))
        self.assertFalse(a.complete)
        self.assertTrue(q.available(True))
        self.assertTrue(a.complete)
        self.assertEqual(len(q.slots),1)
        self.assertIs(q.slots[0][0],b)
    def test_reap_and_close(self):
        q=UploadQueue(Torch())
        q.slots=[(Event(True),object()),(Event(False),object())]
        q.reap()
        self.assertEqual(len(q.slots),1)
        q.close()
        self.assertTrue(q.stream.closed)
        self.assertEqual(q.slots,[])
if __name__=="__main__":
    unittest.main()
