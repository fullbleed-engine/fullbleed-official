Keep a listening log
====================

Back at your desk, copy each original WAV file to a dated folder.
Keep a plain text log beside the audio. It should still make sense
when the details of the walk have faded.

Name the takes
--------------

.. py:function:: take_name(stop, number)

   Return a short file name for one stop and take number.
   Use a place you can find on a map.

.. code-block:: python

   def take_name(stop, number):
       return f"{stop}-{number:02d}.wav"

   print(take_name("arch", 1))
   print(take_name("river", 2))

Use the `Python wave module <https://docs.python.org/3/library/wave.html>`_
to check the duration and sample rate of uncompressed PCM recordings.

Listen again
------------

#. Play the two takes at the same volume. Listen for the train.
#. Read your map from :doc:`index`. Did you hear the same layers?
#. Compare your notes with the table in :doc:`field/meter`.
   Write down one sound you missed on the walk.

.. warning::

   Keep the originals. Make a separate copy for trimming, fades and
   any changes in level.
