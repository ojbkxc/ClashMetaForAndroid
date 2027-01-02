import os
import unittest
import urllib.error
from unittest.mock import patch
import fresh_empty_create_release as fresh

class FreshGuardTests(unittest.TestCase):
    def test_release_inventory(self):
        class Fake:
            rows=[]
            def list_releases(self): return self.rows
        api=Fake()
        self.assertEqual(fresh.protected_identity(api,'v2.0.4'),[])
        api.rows=[{'id':4,'tag_name':'v2.0.4'}]
        with self.assertRaises(ValueError): fresh.protected_identity(api,'v2.0.4')
        self.assertEqual(fresh.protected_identity(api,'v2.0.4',4),[])
        api.rows += [{'id':5,'tag_name':'v2.1.0'}]
        with self.assertRaises(ValueError): fresh.protected_identity(api,'v2.0.4',4)
        api.rows=[]
        with self.assertRaises(ValueError): fresh.protected_identity(api,'v2.0.4',4)
    def test_target_and_other_tags(self):
        class Fake:
            tags={'refs/tags/other':'d'*40}
            def tag_inventory(self): return self.tags
            def tag_sha(self,tag): return self.tags.get('refs/tags/'+tag)
        api=Fake()
        self.assertEqual(fresh.observed_tags(api,'v2.0.4'),api.tags)
        api.tags['refs/tags/v2.0.4']='a'*40
        with self.assertRaises(ValueError): fresh.observed_tags(api,'v2.0.4')
        self.assertEqual(fresh.observed_tags(api,'v2.0.4','a'*40),{'refs/tags/other':'d'*40})
        api.tags['refs/tags/v2.0.3']='b'*40
        with self.assertRaises(ValueError): fresh.observed_tags(api,'v2.0.4','a'*40)
    def test_version(self):
        fresh.check_version('2.0.4',200052)
        for version,code in [('2.0.4',200051),('2.0.5',200052)]:
            with self.assertRaises(ValueError): fresh.check_version(version,code)
    def test_paginated_inventory_and_no_generic_mutation(self):
        api=fresh.FreshGitHubClient('a'*40)
        with self.assertRaises(ValueError): api.api('releases/4',method='DELETE')
        with patch.object(api,'api',return_value=[[],[{'id':4}]]) as get:
            self.assertEqual(api.list_releases(),[{'id':4}]); get.assert_called_once_with('releases?per_page=100',paged=True)
        with patch.object(api,'api',return_value=[]):
            with self.assertRaises(ValueError): api.list_releases()
    def test_latest_requires_actual_404_not_other_failure(self):
        api=fresh.FreshGitHubClient('a'*40)
        with patch.dict(os.environ,{'GH_TOKEN':'synthetic-test-only'}),patch('urllib.request.build_opener') as op:
            op.return_value.open.side_effect=urllib.error.HTTPError('https://api.github.com/',404,'Not Found',None,None)
            self.assertIsNone(api.latest_release_id())
            op.return_value.open.side_effect=urllib.error.HTTPError('https://api.github.com/',403,'Forbidden',None,None)
            with self.assertRaises(urllib.error.HTTPError) as ctx: api.latest_release_id()
            self.assertEqual(ctx.exception.code,403)

if __name__=='__main__': unittest.main()
